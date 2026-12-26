package dev.telka;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.math.BigInteger;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.NetworkInterface;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.security.GeneralSecurityException;
import java.security.KeyFactory;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.MessageDigest;
import java.security.Principal;
import java.security.PrivateKey;
import java.security.PublicKey;
import java.security.SecureRandom;
import java.security.Signature;
import java.security.cert.CertificateException;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.security.interfaces.RSAPublicKey;
import java.security.spec.PKCS8EncodedKeySpec;
import java.util.Arrays;
import java.util.Locale;
import javax.net.ssl.KeyManager;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLEngine;
import javax.net.ssl.SSLException;
import javax.net.ssl.SSLSocket;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509ExtendedKeyManager;
import javax.net.ssl.X509ExtendedTrustManager;

/**
 * A TLS connection to the TV's own remote service, with a client certificate. It goes there directly
 * or through a relay in the network, which passes the encrypted bytes on as they are. It only carries
 * bytes; the protocol is in Rust, in src/remote/system/. This part uses the platform's TLS, so that
 * the APK needs none of its own.
 *
 * It uses nothing of Android, so that it can also be tried on a computer.
 */
final class SecureLink {
    /** The service expects RSA: the pairing secret is made of the modulus and the exponent. */
    private static final int KEY_BITS = 2048;

    private final X509Certificate certificate;
    private final PrivateKey key;
    private final String relay;
    private volatile Socket socket;
    private InputStream in;
    private OutputStream out;
    private PublicKey serverKey;
    private volatile boolean refused;
    private volatile boolean reached;

    /**
     * Loads the identity of this TV's telka from the directory, or creates it. Takes a while then.
     *
     * @param relay the only host besides this device that may be contacted, or "" for none
     */
    SecureLink(String directory, String relay) throws GeneralSecurityException, IOException {
        this.relay = relay;
        File keyFile = new File(directory, "system-remote.key");
        File certificateFile = new File(directory, "system-remote.crt");
        synchronized (SecureLink.class) {
            // The certificate is written last, so it is there only if both are.
            if (!certificateFile.exists()) {
                KeyPairGenerator generator = KeyPairGenerator.getInstance("RSA");
                generator.initialize(KEY_BITS);
                KeyPair pair = generator.generateKeyPair();
                save(keyFile, pair.getPrivate().getEncoded());
                save(certificateFile, selfSigned(pair));
            }
        }
        key = KeyFactory.getInstance("RSA").generatePrivate(new PKCS8EncodedKeySpec(Files.readAllBytes(keyFile.toPath())));
        certificate = (X509Certificate) CertificateFactory.getInstance("X.509")
                .generateCertificate(new ByteArrayInputStream(Files.readAllBytes(certificateFile.toPath())));
    }

    private static void save(File file, byte[] content) throws IOException {
        File draft = new File(file.getPath() + ".new");
        try (FileOutputStream stream = new FileOutputStream(draft)) {
            stream.write(content);
            stream.getFD().sync();
        }
        if (!draft.renameTo(file)) {
            throw new IOException("cannot write " + file);
        }
    }

    /**
     * Connects to the service on this device or behind the relay. Returns "" or what went wrong;
     * {@link #refused} and {@link #reached} tell more.
     *
     * @param pin the public key that the service must have, from {@link #serverPublicKey} when
     *     pairing. It may only be empty with `pairing`: then any RSA key will do, because the
     *     pairing secret proves both keys to both sides. The relay is never used without a pin.
     */
    String open(String host, int port, int connectMs, int silenceMs, byte[] pin, boolean pairing) {
        if (pin.length == 0 && !pairing) {
            return "not paired";
        }
        Socket plain = new Socket();
        try {
            InetAddress address = InetAddress.getByName(host);
            boolean throughRelay = !pairing && !relay.isEmpty() && host.equals(relay);
            if (!throughRelay && !isThisDevice(address)) {
                return host + " is not this device";
            }
            plain.connect(new InetSocketAddress(address, port), connectMs);
            reached = true;
            plain.setTcpNoDelay(true);
            SSLContext context = SSLContext.getInstance("TLS");
            context.init(new KeyManager[] {new Identity()}, new TrustManager[] {new PinnedServer(pin)}, null);
            SSLSocket secure = (SSLSocket) context.getSocketFactory().createSocket(plain, host, port, true);
            secure.setUseClientMode(true);
            secure.setSoTimeout(silenceMs);
            secure.startHandshake();
            serverKey = secure.getSession().getPeerCertificates()[0].getPublicKey();
            in = secure.getInputStream();
            out = secure.getOutputStream();
            socket = secure;
            return "";
        } catch (IOException | GeneralSecurityException | RuntimeException e) {
            refused = isDistrust(e);
            close(plain);
            return describe(e);
        }
    }

    /** Without a pin nothing vouches for whoever answers, so then it must be on this device. */
    private static boolean isThisDevice(InetAddress address) throws IOException {
        return address.isLoopbackAddress() || NetworkInterface.getByInetAddress(address) != null;
    }

    /**
     * Whether one side does not trust the other: the service does not know telka's certificate, or
     * does not have the pinned key.
     */
    boolean refused() {
        return refused;
    }

    /** Whether the host accepted the connection, whatever came of it. */
    boolean reached() {
        return reached;
    }

    byte[] clientKey() {
        return numbers(certificate.getPublicKey());
    }

    byte[] serverKey() {
        return numbers(serverKey);
    }

    /** The pin for later connections. */
    byte[] serverPublicKey() {
        return serverKey.getEncoded();
    }

    /** Waits for the next bytes. Nothing means that the connection is over. */
    byte[] read() {
        byte[] buffer = new byte[4096];
        try {
            int length = in.read(buffer);
            return length <= 0 ? new byte[0] : Arrays.copyOf(buffer, length);
        } catch (IOException | RuntimeException e) {
            // With TLS 1.3 the server looks at the certificate only after the handshake.
            refused = isDistrust(e);
            return new byte[0];
        }
    }

    /** Returns "" or what went wrong. */
    synchronized String write(byte[] bytes) {
        try {
            out.write(bytes);
            out.flush();
            return "";
        } catch (IOException | RuntimeException e) {
            return describe(e);
        }
    }

    void close() {
        close(socket);
    }

    private static void close(Socket socket) {
        try {
            if (socket != null) {
                socket.close();
            }
        } catch (IOException | RuntimeException e) {
            // It is of no more use either way.
        }
    }

    /** Whether one side rejected the other. A service that just goes away also looks like a failure of TLS. */
    private static boolean isDistrust(Exception e) {
        if (!(e instanceof SSLException)) {
            return false;
        }
        for (Throwable cause = e; cause != null; cause = cause.getCause()) {
            // The service's answer to a certificate that it does not know is a TLS alert.
            if (cause instanceof CertificateException || String.valueOf(cause.getMessage()).toLowerCase(Locale.ROOT).contains("alert")) {
                return true;
            }
        }
        return false;
    }

    private static String describe(Exception e) {
        return e.getMessage() == null ? e.getClass().getSimpleName() : e.getMessage();
    }

    /** Modulus and exponent without leading zeros, one after the other, as the pairing secret needs them. */
    private static byte[] numbers(PublicKey key) {
        RSAPublicKey rsa = (RSAPublicKey) key;
        return join(unsigned(rsa.getModulus()), unsigned(rsa.getPublicExponent()));
    }

    private static byte[] unsigned(BigInteger number) {
        byte[] bytes = number.toByteArray();
        return bytes[0] == 0 ? Arrays.copyOfRange(bytes, 1, bytes.length) : bytes;
    }

    /** Offers the certificate whatever the server asks for. The usual one may find no match and send none. */
    private final class Identity extends X509ExtendedKeyManager {
        private static final String ALIAS = "telka";

        @Override
        public String chooseClientAlias(String[] types, Principal[] issuers, Socket socket) {
            return ALIAS;
        }

        @Override
        public String chooseEngineClientAlias(String[] types, Principal[] issuers, SSLEngine engine) {
            return ALIAS;
        }

        @Override
        public X509Certificate[] getCertificateChain(String alias) {
            return new X509Certificate[] {certificate};
        }

        @Override
        public PrivateKey getPrivateKey(String alias) {
            return key;
        }

        @Override
        public String[] getClientAliases(String type, Principal[] issuers) {
            return new String[] {ALIAS};
        }

        @Override
        public String[] getServerAliases(String type, Principal[] issuers) {
            return null;
        }

        @Override
        public String chooseServerAlias(String type, Principal[] issuers, Socket socket) {
            return null;
        }
    }

    /**
     * The service signs its own certificate, so no authority can vouch for it. What counts is its
     * key, which must be the one seen when pairing.
     */
    private static final class PinnedServer extends X509ExtendedTrustManager {
        private static final int LEAST_BITS = 1024;

        /** Empty while pairing. */
        private final byte[] pin;

        PinnedServer(byte[] pin) {
            this.pin = pin.clone();
        }

        private void check(X509Certificate[] chain) throws CertificateException {
            if (chain == null || chain.length == 0 || !(chain[0].getPublicKey() instanceof RSAPublicKey)) {
                throw new CertificateException("the service has no RSA key");
            }
            RSAPublicKey key = (RSAPublicKey) chain[0].getPublicKey();
            if (key.getModulus().bitLength() < LEAST_BITS || key.getPublicExponent().bitLength() < 2) {
                throw new CertificateException("the service has a weak key");
            }
            // In constant time.
            if (pin.length != 0 && !MessageDigest.isEqual(pin, key.getEncoded())) {
                throw new CertificateException("the service has another key than when it was paired");
            }
        }

        @Override
        public void checkServerTrusted(X509Certificate[] chain, String type) throws CertificateException {
            check(chain);
        }

        @Override
        public void checkServerTrusted(X509Certificate[] chain, String type, Socket socket) throws CertificateException {
            check(chain);
        }

        @Override
        public void checkServerTrusted(X509Certificate[] chain, String type, SSLEngine engine) throws CertificateException {
            check(chain);
        }

        @Override
        public void checkClientTrusted(X509Certificate[] chain, String type) throws CertificateException {
            throw new CertificateException("telka is no server here");
        }

        @Override
        public void checkClientTrusted(X509Certificate[] chain, String type, Socket socket) throws CertificateException {
            checkClientTrusted(chain, type);
        }

        @Override
        public void checkClientTrusted(X509Certificate[] chain, String type, SSLEngine engine) throws CertificateException {
            checkClientTrusted(chain, type);
        }

        @Override
        public X509Certificate[] getAcceptedIssuers() {
            return new X509Certificate[0];
        }
    }

    // A self-signed certificate. Android has no public API for one outside its key store, whose keys
    // are not reliable for TLS on every TV.

    private static byte[] selfSigned(KeyPair pair) throws GeneralSecurityException {
        byte[] sha256WithRsa = der(0x30, oid(0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b), der(0x05));
        byte[] name = der(0x30, der(0x31, der(0x30, oid(0x55, 0x04, 0x03), der(0x0c, ascii("telka")))));
        // Fixed, because a TV may not know the time yet. The end is the last that this format can hold.
        byte[] validity = der(0x30, der(0x17, ascii("200101000000Z")), der(0x17, ascii("491231235959Z")));
        byte[] authority = der(0x30, oid(0x55, 0x1d, 0x13), der(0x04, der(0x30, der(0x01, new byte[] {(byte) 0xff}))));
        byte[] otherName = der(0x30, oid(0x55, 0x1d, 0x11), der(0x04, der(0x30, der(0x82, ascii("telka")))));
        byte[] serial = new byte[8];
        new SecureRandom().nextBytes(serial);
        serial[0] = (byte) (serial[0] & 0x3f | 0x40);
        byte[] content = der(0x30,
                der(0xa0, der(0x02, new byte[] {2})),
                der(0x02, serial),
                sha256WithRsa,
                name,
                validity,
                name,
                pair.getPublic().getEncoded(),
                der(0xa3, der(0x30, authority, otherName)));
        Signature signature = Signature.getInstance("SHA256withRSA");
        signature.initSign(pair.getPrivate());
        signature.update(content);
        return der(0x30, content, sha256WithRsa, der(0x03, new byte[1], signature.sign()));
    }

    private static byte[] oid(int... bytes) {
        byte[] content = new byte[bytes.length];
        for (int i = 0; i < bytes.length; i++) {
            content[i] = (byte) bytes[i];
        }
        return der(0x06, content);
    }

    private static byte[] ascii(String text) {
        return text.getBytes(StandardCharsets.US_ASCII);
    }

    private static byte[] der(int tag, byte[]... parts) {
        byte[] content = join(parts);
        int length = content.length;
        byte[] head = length < 0x80 ? new byte[] {(byte) tag, (byte) length}
                : length < 0x100 ? new byte[] {(byte) tag, (byte) 0x81, (byte) length}
                : new byte[] {(byte) tag, (byte) 0x82, (byte) (length >> 8), (byte) length};
        return join(head, content);
    }

    private static byte[] join(byte[]... parts) {
        ByteArrayOutputStream all = new ByteArrayOutputStream();
        for (byte[] part : parts) {
            all.write(part, 0, part.length);
        }
        return all.toByteArray();
    }
}
