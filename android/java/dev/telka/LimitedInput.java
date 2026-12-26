package dev.telka;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.function.BooleanSupplier;

/** Reads what another app supplies, which may never end. */
final class LimitedInput {
    private LimitedInput() {}

    /** Everything in the stream. Fails if that is more than `max` bytes, or once `stop` says so. */
    static byte[] read(InputStream in, int max, BooleanSupplier stop) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        byte[] buffer = new byte[16384];
        while (true) {
            if (stop.getAsBoolean()) {
                throw new IOException("stopped");
            }
            int count = in.read(buffer);
            if (count < 0) {
                return bytes.toByteArray();
            }
            if (count > max - bytes.size()) {
                throw new IOException("more than " + max + " bytes");
            }
            bytes.write(buffer, 0, count);
        }
    }
}
