package dev.telka;

import java.io.File;
import java.io.IOException;
import java.net.InetAddress;
import java.net.NetworkInterface;
import java.nio.file.Files;
import java.security.KeyFactory;
import java.security.KeyStore;
import java.security.PrivateKey;
import java.security.cert.Certificate;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.security.spec.PKCS8EncodedKeySpec;
import java.util.Arrays;
import java.util.Collections;
import java.util.concurrent.atomic.AtomicInteger;
import javax.net.ssl.KeyManagerFactory;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLServerSocket;
import javax.net.ssl.SSLSocket;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509TrustManager;

/** Connects to fake services with real TLS. Run by test.sh. */
final class SecureLinkTest {
    private static final byte[] NO_PIN = new byte[0];

    /** Sends back what it gets, and wants a client certificate, as the TV's service does. */
    private static final class Service implements AutoCloseable {
        final SSLServerSocket socket;
        final AtomicInteger bytes = new AtomicInteger();
        final AtomicInteger connections = new AtomicInteger();
        volatile Certificate client;

        Service(KeyStore identity, String protocol) throws Exception {
            KeyManagerFactory keys = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm());
            keys.init(identity, new char[0]);
            SSLContext context = SSLContext.getInstance("TLS");
            context.init(keys.getKeyManagers(), new TrustManager[] {new X509TrustManager() {
                @Override
                public void checkClientTrusted(X509Certificate[] chain, String type) {}

                @Override
                public void checkServerTrusted(X509Certificate[] chain, String type) {}

                @Override
                public X509Certificate[] getAcceptedIssuers() {
                    return new X509Certificate[0];
                }
            }}, null);
            socket = (SSLServerSocket) context.getServerSocketFactory().createServerSocket(0);
            socket.setNeedClientAuth(true);
            socket.setEnabledProtocols(new String[] {protocol});
            Thread thread = new Thread(this::serve);
            thread.setDaemon(true);
            thread.start();
        }

        private void serve() {
            while (!socket.isClosed()) {
                try (SSLSocket peer = (SSLSocket) socket.accept()) {
                    connections.incrementAndGet();
                    byte[] buffer = new byte[100];
                    for (int length; (length = peer.getInputStream().read(buffer)) > 0; ) {
                        client = peer.getSession().getPeerCertificates()[0];
                        bytes.addAndGet(length);
                        peer.getOutputStream().write(buffer, 0, length);
                    }
                } catch (IOException e) {
                    // A client that went away.
                }
            }
        }

        int port() {
            return socket.getLocalPort();
        }

        @Override
        public void close() throws IOException {
            socket.close();
        }
    }

    private static void check(boolean fine, String what) {
        if (!fine) {
            throw new AssertionError(what);
        }
        System.out.println("ok: " + what);
    }

    private static String directory() throws IOException {
        File directory = Files.createTempDirectory("telka-test").toFile();
        directory.deleteOnExit();
        return directory.getPath();
    }

    /** SecureLink also makes the certificates of the fake services. */
    private static KeyStore identity() throws Exception {
        String directory = directory();
        new SecureLink(directory, "");
        PrivateKey key = KeyFactory.getInstance("RSA").generatePrivate(
                new PKCS8EncodedKeySpec(Files.readAllBytes(new File(directory, "system-remote.key").toPath())));
        return store(key, certificate(directory));
    }

    private static X509Certificate certificate(String directory) throws Exception {
        try (java.io.InputStream file = Files.newInputStream(new File(directory, "system-remote.crt").toPath())) {
            return (X509Certificate) CertificateFactory.getInstance("X.509").generateCertificate(file);
        }
    }

    private static KeyStore store(PrivateKey key, Certificate certificate) throws Exception {
        KeyStore store = KeyStore.getInstance("PKCS12");
        store.load(null, null);
        store.setKeyEntry("service", key, new char[0], new Certificate[] {certificate});
        return store;
    }

    /** An elliptic curve key, which the pairing secret has no place for. Made by the JDK's keytool. */
    private static KeyStore ellipticIdentity() throws Exception {
        File file = new File(directory(), "ec.p12");
        String keytool = System.getProperty("java.home") + "/bin/keytool";
        int status = new ProcessBuilder(keytool, "-genkeypair", "-keystore", file.getPath(), "-storetype", "PKCS12",
                "-storepass", "secret", "-alias", "ec", "-keyalg", "EC", "-dname", "CN=ec").start().waitFor();
        check(status == 0, "an elliptic curve certificate for the test");
        KeyStore made = KeyStore.getInstance("PKCS12");
        try (java.io.InputStream stream = Files.newInputStream(file.toPath())) {
            made.load(stream, "secret".toCharArray());
        }
        return store((PrivateKey) made.getKey("ec", "secret".toCharArray()), made.getCertificate("ec"));
    }

    private static boolean echoes(SecureLink link) {
        return link.write(new byte[] {1, 2, 3}).isEmpty() && Arrays.equals(link.read(), new byte[] {1, 2, 3});
    }

    private static void pairsAndPins(KeyStore own, KeyStore other, String protocol) throws Exception {
        String directory = directory();
        try (Service service = new Service(own, protocol); Service impostor = new Service(other, protocol)) {
            SecureLink pairing = new SecureLink(directory, "");
            check(pairing.open("127.0.0.1", service.port(), 1000, 1000, NO_PIN, true).isEmpty() && echoes(pairing),
                    protocol + ": pairing needs no pin");
            check(service.client.equals(certificate(directory)), protocol + ": the service gets telka's certificate");
            check(pairing.clientKey().length == 256 + 3 && pairing.serverKey().length == 256 + 3,
                    protocol + ": keys are modulus and exponent without leading zeros");
            byte[] pin = pairing.serverPublicKey();
            pairing.close();

            SecureLink link = new SecureLink(directory, "");
            check(link.open("127.0.0.1", service.port(), 1000, 1000, pin, false).isEmpty() && echoes(link),
                    protocol + ": the paired service is accepted");
            check(Arrays.equals(link.clientKey(), pairing.clientKey()), protocol + ": telka keeps its key");
            link.close();
            check(link.read().length == 0, protocol + ": closing ends reading");

            SecureLink wrong = new SecureLink(directory, "");
            String error = wrong.open("127.0.0.1", impostor.port(), 1000, 1000, pin, false);
            check(!error.isEmpty() && wrong.refused(), protocol + ": a service with another key is rejected: " + error);
            check(!wrong.write(new byte[] {9}).isEmpty() && impostor.bytes.get() == 0, protocol + ": and gets nothing");
        }
    }

    /** The addresses are reserved for documentation, so nothing answers there. */
    private static void goesThroughTheRelay(Service service, byte[] pin) throws Exception {
        String relay = "192.0.2.1";
        SecureLink link = new SecureLink(directory(), relay);
        String error = link.open(relay, service.port(), 200, 1000, pin, false);
        check(!error.isEmpty() && !error.contains("not this device") && !link.reached() && !link.refused(),
                "the relay is contacted with a pin: " + error);
        for (byte[] any : new byte[][] {NO_PIN, pin}) {
            link = new SecureLink(directory(), relay);
            check(link.open(relay, service.port(), 200, 1000, any, true).contains("not this device") && !link.reached(),
                    "but never to pair");
        }
        link = new SecureLink(directory(), relay);
        check(link.open(relay, service.port(), 200, 1000, NO_PIN, false).equals("not paired"), "nor without a pin");
        check(link.open("192.0.2.2", service.port(), 200, 1000, pin, false).contains("not this device"),
                "and no other device is, even with a pin");
        link = new SecureLink(directory(), "127.0.0.1");
        check(link.open("127.0.0.1", service.port(), 1000, 1000, pin, false).isEmpty() && link.reached() && echoes(link),
                "a relay that answers with the paired key is accepted");
        link.close();
    }

    public static void main(String[] args) throws Exception {
        KeyStore own = identity();
        KeyStore other = identity();
        pairsAndPins(own, other, "TLSv1.3");
        pairsAndPins(own, other, "TLSv1.2");

        X509Certificate certificate = (X509Certificate) own.getCertificate("service");
        certificate.verify(certificate.getPublicKey());
        certificate.checkValidity();
        check(certificate.getSubjectX500Principal().getName().equals("CN=telka"), "the certificate is well-formed");

        try (Service service = new Service(own, "TLSv1.3"); Service elliptic = new Service(ellipticIdentity(), "TLSv1.3")) {
            SecureLink link = new SecureLink(directory(), "");
            check(!link.open("127.0.0.1", service.port(), 1000, 1000, NO_PIN, false).isEmpty()
                    && service.connections.get() == 0, "without a pin there is no connection, except to pair");
            check(!link.open("127.0.0.1", elliptic.port(), 1000, 1000, NO_PIN, true).isEmpty() && link.refused(),
                    "a key that is not RSA is rejected even when pairing");
            link = new SecureLink(directory(), "");
            check(link.open("192.0.2.1", service.port(), 1000, 1000, NO_PIN, true).contains("not this device")
                    && !link.refused(), "other devices are never contacted");
            goesThroughTheRelay(service, own.getCertificate("service").getPublicKey().getEncoded());
            try (java.net.ServerSocket mute = new java.net.ServerSocket(0)) {
                Thread thread = new Thread(() -> {
                    try {
                        mute.accept().close();
                    } catch (IOException e) {
                        // The test is over.
                    }
                });
                thread.start();
                link = new SecureLink(directory(), "");
                check(!link.open("127.0.0.1", mute.getLocalPort(), 1000, 1000, NO_PIN, true).isEmpty() && !link.refused(),
                        "a service that goes away has not refused telka");
            }
            for (NetworkInterface network : Collections.list(NetworkInterface.getNetworkInterfaces())) {
                for (InetAddress address : Collections.list(network.getInetAddresses())) {
                    if (address.isSiteLocalAddress() && network.isUp()) {
                        link = new SecureLink(directory(), "");
                        check(link.open(address.getHostAddress(), service.port(), 1000, 1000, NO_PIN, true).isEmpty(),
                                "an address of this device's own works");
                        link.close();
                        return;
                    }
                }
            }
            System.out.println("skipped: this computer has no address in a home network");
        }
    }
}
