package org.chethan.cardigann;

/** Java mirror of the Kotlin `CardigannNative` object, for the JVM smoke test. */
public final class CardigannNative {
    public static final CardigannNative INSTANCE = new CardigannNative();
    static { System.loadLibrary("cardigann"); }
    public native String nativeVersion();
    public native String nativeLastError();
    public native long nativeClientNew(String defsDir, String flaresolverrUrl, long timeoutSecs);
    public native void nativeClientFree(long handle);
    public native int nativeAddLink(long handle, String defId, String url);
    public native int nativeSync(long handle, boolean force);
    public native String nativeSearch(long handle, String defId, String query, String cat);
    public native String nativeSearchAll(long handle, String query, String cat);
    public native String nativeAudit(long handle);
    public native String nativeRunnableIds(long handle);
    public native long nativeSearchStream(long handle, String defId, String query, String cat,
                                          CardigannCallback callback);
    public native void nativeRequestCancel(long req);
    public native void nativeRequestFree(long req);

    public interface CardigannCallback {
        void onRows(String defId, String rowsJson, String error, boolean done);
    }
}
