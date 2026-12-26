package dev.telka;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;

public final class LimitedInputTest {
    public static void main(String[] args) throws IOException {
        byte[] data = new byte[40000];
        data[39999] = 7;
        byte[] read = LimitedInput.read(new ByteArrayInputStream(data), data.length, () -> false);
        check(java.util.Arrays.equals(read, data), "all of it is read, up to the limit");
        check(fails(new ByteArrayInputStream(data), () -> false), "one byte too many fails");
        InputStream endless = new InputStream() {
            @Override
            public int read() {
                return 1;
            }
        };
        check(fails(endless, () -> false), "an endless stream fails");
        int[] asked = {0};
        check(fails(endless, () -> ++asked[0] > 1) && asked[0] == 2, "it stops when told to");
        System.out.println("LimitedInput: ok");
    }

    private static boolean fails(InputStream in, java.util.function.BooleanSupplier stop) {
        try {
            LimitedInput.read(in, 39999, stop);
            return false;
        } catch (IOException e) {
            return true;
        }
    }

    private static void check(boolean holds, String what) {
        if (!holds) {
            throw new AssertionError(what);
        }
    }
}
