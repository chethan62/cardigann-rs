package org.chethan.cardigann;

import java.util.concurrent.*;

/** JVM smoke test for the JNI bridge: same class/method shape as the Kotlin
 *  wrapper, so this proves the JNI symbols + callback path on a real JVM. */
public class JniSmoke {
    public static void main(String[] args) throws Exception {
        CardigannNative n = CardigannNative.INSTANCE;
        String defs = args.length > 0 ? args[0] : null;
        System.out.println("version " + n.nativeVersion());
        long h = n.nativeClientNew(defs, null, 10);
        if (h == 0) throw new IllegalStateException("clientNew: " + n.nativeLastError());
        String ids = n.nativeRunnableIds(h);
        System.out.println("runnableIds " + ids.substring(0, Math.min(ids.length(), 40)) + "...");
        String audit = n.nativeAudit(h);
        System.out.println("audit " + audit.substring(0, Math.min(audit.length(), 60)) + "...");
        String rows = n.nativeSearch(h, "thepiratebay", "ubuntu", null);
        System.out.println("search rows " + rows.substring(0, Math.min(rows.length(), 80)) + "...");

        CountDownLatch done = new CountDownLatch(1);
        final int[] calls = {0};
        long req = n.nativeSearchStream(h, "thepiratebay", "ubuntu", null,
            (id, rowsJson, err, isDone) -> {
                calls[0]++;
                if (isDone) {
                    System.out.println("stream done after " + calls[0] + " calls");
                    done.countDown();
                } else if (rowsJson != null) {
                    System.out.println("stream " + id + " rows " + rowsJson.substring(0, Math.min(rowsJson.length(), 50)) + "...");
                } else {
                    System.out.println("stream " + id + " error " + err);
                }
            });
        if (req == 0) throw new IllegalStateException("searchStream: " + n.nativeLastError());
        if (!done.await(30, TimeUnit.SECONDS)) throw new IllegalStateException("stream timeout");
        n.nativeRequestFree(req);
        n.nativeClientFree(h);
        System.out.println("OK");
    }
}
