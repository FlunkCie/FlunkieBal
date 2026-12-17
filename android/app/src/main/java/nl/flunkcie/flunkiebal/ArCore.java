package nl.flunkcie.flunkiebal;

import android.content.Context;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraManager;
import android.media.Image;
import android.opengl.EGL14;
import android.opengl.EGLConfig;
import android.opengl.EGLContext;
import android.opengl.EGLDisplay;
import android.opengl.EGLSurface;
import android.opengl.GLES11Ext;
import android.opengl.GLES20;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Log;

import com.google.ar.core.Anchor;
import com.google.ar.core.Camera;
import com.google.ar.core.CameraConfig;
import com.google.ar.core.CameraConfigFilter;
import com.google.ar.core.CameraIntrinsics;
import com.google.ar.core.Config;
import com.google.ar.core.Frame;
import com.google.ar.core.LightEstimate;
import com.google.ar.core.Plane;
import com.google.ar.core.Pose;
import com.google.ar.core.Session;
import com.google.ar.core.TrackingState;
import com.google.ar.core.exceptions.NotYetAvailableException;
import com.google.ar.core.exceptions.UnavailableApkTooOldException;
import com.google.ar.core.exceptions.UnavailableArcoreNotInstalledException;
import com.google.ar.core.exceptions.UnavailableDeviceNotCompatibleException;
import com.google.ar.core.exceptions.UnavailableSdkTooOldException;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.EnumSet;
import java.util.List;

/**
 * AR with ARCore, on a thread of its own: tracking (the camera's pose in metres, gravity up), the floor
 * (the lowest level plane it has found) and the room's light. ARCore wants a GL context to put the camera
 * into, which the game (wgpu, often Vulkan) doesn't have: so a small one of its own here, and the picture
 * goes to the game from the CPU copy (acquireCameraImage, YUV).
 * Each frame goes over as one byte array: a 128-byte header (little-endian, see `ar::parse_frame`), the
 * picture in I420, then the level surfaces ARCore has found (count; each: height, corners, corners' x z).
 */
final class ArCore {
    private static final String TAG = "flunkiebal";
    static final int HEADER = 128;
    private final MainActivity act;
    /** "off", "starting", "on", "unsupported", "error" (asking and installing are MainActivity's) */
    volatile String state = "off";
    private boolean wanted = false;
    private boolean running = false;
    private HandlerThread thread;
    private Handler h;
    private Session session;
    private Anchor anchor;
    private int rot;

    private EGLDisplay dpy;
    private EGLContext ctx;
    private EGLSurface surf;

    // three buffers: one being written, the newest frame, and the one the game took last (still being copied)
    private final byte[][] bufs = new byte[3][];
    private int readyIx = -1, takenIx = -1;

    ArCore(MainActivity a) {
        act = a;
    }

    void start() {
        wanted = true;
        if (thread == null) {
            thread = new HandlerThread("arcore");
            thread.start();
            h = new Handler(thread.getLooper());
        }
        h.post(this::open);
    }

    void stop() {
        wanted = false;
        if (h == null) return;
        h.post(() -> {
            close();
            state = "off";
        });
    }

    /** The activity goes to the background: ARCore lets the camera go. */
    void pause() {
        if (h == null) return;
        h.post(() -> {
            running = false;
            if (session != null) session.pause();
        });
    }

    void resume() {
        if (h == null || !wanted) return;
        h.post(this::open);
    }

    /** The newest frame since the last call, or null. */
    synchronized byte[] take() {
        if (readyIx < 0) return null;
        takenIx = readyIx;
        readyIx = -1;
        return bufs[takenIx];
    }

    /** Pin the match here (metres, ARCore's world; turned `yaw` about up), so ARCore keeps it put as it learns the room. */
    void anchor(float x, float y, float z, float yaw) {
        if (h == null) return;
        h.post(() -> {
            if (session == null) return;
            if (anchor != null) anchor.detach();
            float s = (float) Math.sin(yaw / 2), c = (float) Math.cos(yaw / 2);
            try {
                anchor = session.createAnchor(new Pose(new float[] { x, y, z }, new float[] { 0, s, 0, c }));
            } catch (Exception e) {
                Log.w(TAG, "ar: anchor", e);
                anchor = null;
            }
        });
    }

    void unanchor() {
        if (h == null) return;
        h.post(() -> {
            if (anchor != null) anchor.detach();
            anchor = null;
        });
    }

    // ---------- on the thread ----------
    private void open() {
        if (!wanted) return;
        try {
            if (session == null) {
                state = "starting";
                if (!gl()) {
                    state = "error";
                    return;
                }
                session = new Session(act);
                Config c = new Config(session);
                c.setPlaneFindingMode(Config.PlaneFindingMode.HORIZONTAL);
                c.setLightEstimationMode(Config.LightEstimationMode.AMBIENT_INTENSITY);
                c.setFocusMode(Config.FocusMode.AUTO);
                c.setUpdateMode(Config.UpdateMode.BLOCKING);
                session.configure(c);
                pickCamera();
                int[] t = new int[1];
                GLES20.glGenTextures(1, t, 0);
                GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, t[0]);
                GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR);
                GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR);
                session.setCameraTextureName(t[0]);
                android.util.DisplayMetrics dm = act.getResources().getDisplayMetrics();
                session.setDisplayGeometry(android.view.Surface.ROTATION_0, dm.widthPixels, dm.heightPixels);
            }
            session.resume();
            running = true;
            state = "on";
            h.post(tick);
        } catch (UnavailableDeviceNotCompatibleException e) {
            state = "unsupported";
        } catch (UnavailableArcoreNotInstalledException | UnavailableApkTooOldException | UnavailableSdkTooOldException e) {
            Log.w(TAG, "ar: arcore " + e);
            state = "unsupported";
        } catch (Exception e) {
            Log.w(TAG, "ar: start", e);
            state = "error";
        }
    }

    /** A picture for the CPU as near 1280×720 as there is, at 30 frames a second, no depth sensor. */
    private void pickCamera() {
        CameraConfigFilter f = new CameraConfigFilter(session)
                .setTargetFps(EnumSet.of(CameraConfig.TargetFps.TARGET_FPS_30))
                .setDepthSensorUsage(EnumSet.of(CameraConfig.DepthSensorUsage.DO_NOT_USE));
        List<CameraConfig> all = session.getSupportedCameraConfigs(f);
        // which cameras ARCore offers on this phone (an ultrawide would show here as another camera id)
        StringBuilder offered = new StringBuilder();
        for (CameraConfig c : session.getSupportedCameraConfigs(new CameraConfigFilter(session))) {
            offered.append(' ').append(c.getCameraId()).append(':').append(c.getImageSize()).append('/').append(c.getFacingDirection());
        }
        Log.i(TAG, "ar: arcore offers" + offered);
        CameraConfig best = null;
        float bestScore = Float.MAX_VALUE;
        for (CameraConfig c : all) {
            android.util.Size s = c.getImageSize();
            float score = Math.abs(s.getWidth() - 1280) + Math.abs(s.getHeight() - 720) * 1.5f;
            if (score < bestScore) {
                bestScore = score;
                best = c;
            }
        }
        if (best != null) session.setCameraConfig(best);
        CameraConfig cc = session.getCameraConfig();
        int so = 90;
        try {
            CameraManager cm = (CameraManager) act.getSystemService(Context.CAMERA_SERVICE);
            Integer o = cm.getCameraCharacteristics(cc.getCameraId()).get(CameraCharacteristics.SENSOR_ORIENTATION);
            if (o != null) so = o;
        } catch (Exception e) {
            Log.w(TAG, "ar: sensor orientation", e);
        }
        rot = so % 360;
        Log.i(TAG, "ar: arcore camera " + cc.getImageSize() + " for the cpu, texture " + cc.getTextureSize() + ", turn " + rot);
    }

    private boolean gl() {
        if (ctx != null) return true;
        dpy = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY);
        int[] v = new int[2];
        if (!EGL14.eglInitialize(dpy, v, 0, v, 1)) return false;
        int[] attr = { EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT, EGL14.EGL_SURFACE_TYPE, EGL14.EGL_PBUFFER_BIT,
                EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8, EGL14.EGL_BLUE_SIZE, 8, EGL14.EGL_NONE };
        EGLConfig[] cf = new EGLConfig[1];
        int[] n = new int[1];
        if (!EGL14.eglChooseConfig(dpy, attr, 0, cf, 0, 1, n, 0) || n[0] == 0) return false;
        ctx = EGL14.eglCreateContext(dpy, cf[0], EGL14.EGL_NO_CONTEXT, new int[] { EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE }, 0);
        surf = EGL14.eglCreatePbufferSurface(dpy, cf[0], new int[] { EGL14.EGL_WIDTH, 1, EGL14.EGL_HEIGHT, 1, EGL14.EGL_NONE }, 0);
        return EGL14.eglMakeCurrent(dpy, surf, surf, ctx);
    }

    private void close() {
        running = false;
        if (anchor != null) anchor.detach();
        anchor = null;
        if (session != null) {
            session.pause();
            session.close();
        }
        session = null;
        if (ctx != null) {
            EGL14.eglMakeCurrent(dpy, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT);
            EGL14.eglDestroySurface(dpy, surf);
            EGL14.eglDestroyContext(dpy, ctx);
            ctx = null;
        }
        synchronized (this) {
            readyIx = -1;
        }
    }

    private final Runnable tick = new Runnable() {
        @Override
        public void run() {
            if (!running || session == null) return;
            try {
                frame();
            } catch (Exception e) {
                Log.w(TAG, "ar: frame", e);
            }
            h.post(this);
        }
    };

    private final float[] cc = new float[4];
    private byte[] row = new byte[0];

    private void frame() throws Exception {
        Frame f = session.update();
        Camera cam = f.getCamera();
        TrackingState ts = cam.getTrackingState();
        Image img;
        try {
            img = f.acquireCameraImage();
        } catch (NotYetAvailableException e) {
            return;
        }
        try {
            int iw = img.getWidth(), ih = img.getHeight();
            int np = planes();
            int need = HEADER + iw * ih + 2 * (iw / 2) * (ih / 2) + 4 + planeLen * 4;
            int ix;
            synchronized (this) {
                ix = 0;
                while (ix == readyIx || ix == takenIx) ix++;
            }
            if (bufs[ix] == null || bufs[ix].length != need) bufs[ix] = new byte[need];
            byte[] out = bufs[ix];
            ByteBuffer hd = ByteBuffer.wrap(out, 0, HEADER).order(ByteOrder.LITTLE_ENDIAN);
            hd.putInt(0x41524331).putInt(iw).putInt(ih).putInt(rot);
            hd.putInt(ts == TrackingState.TRACKING ? 0 : ts == TrackingState.PAUSED ? 1 : 2);
            hd.putInt(cam.getTrackingFailureReason().ordinal());
            // the camera, as OpenGL has it: x right and y up along the picture as it's read out, looking down −z
            Pose p = cam.getPose();
            hd.putFloat(p.tx()).putFloat(p.ty()).putFloat(p.tz()).putFloat(p.qx()).putFloat(p.qy()).putFloat(p.qz()).putFloat(p.qw());
            CameraIntrinsics in = cam.getImageIntrinsics();
            float[] fl = in.getFocalLength(), pp = in.getPrincipalPoint();
            int[] dim = in.getImageDimensions();
            // the intrinsics are for the picture ARCore reports; scale them to this one if it differs
            float sx = dim[0] > 0 ? iw / (float) dim[0] : 1, sy = dim[1] > 0 ? ih / (float) dim[1] : 1;
            hd.putFloat(fl[0] * sx).putFloat(fl[1] * sy).putFloat(pp[0] * sx).putFloat(pp[1] * sy);
            hd.putFloat(floor(p.ty()));
            LightEstimate le = f.getLightEstimate();
            if (le.getState() == LightEstimate.State.VALID) {
                le.getColorCorrection(cc, 0);
                hd.putFloat(le.getPixelIntensity()).putFloat(cc[0]).putFloat(cc[1]).putFloat(cc[2]);
            } else {
                hd.putFloat(-1).putFloat(1).putFloat(1).putFloat(1);
            }
            Anchor a = anchor;
            if (a != null && a.getTrackingState() == TrackingState.TRACKING) {
                Pose ap = a.getPose();
                hd.putInt(1).putFloat(ap.tx()).putFloat(ap.ty()).putFloat(ap.tz()).putFloat(ap.qx()).putFloat(ap.qy()).putFloat(ap.qz()).putFloat(ap.qw());
            } else {
                hd.putInt(0);
            }
            Image.Plane[] pl = img.getPlanes();
            plane(pl[0], iw, ih, out, HEADER);
            plane(pl[1], iw / 2, ih / 2, out, HEADER + iw * ih);
            plane(pl[2], iw / 2, ih / 2, out, HEADER + iw * ih + (iw / 2) * (ih / 2));
            ByteBuffer pb = ByteBuffer.wrap(out, HEADER + iw * ih + 2 * (iw / 2) * (ih / 2), 4 + planeLen * 4).order(ByteOrder.LITTLE_ENDIAN);
            pb.putInt(np);
            for (int i = 0; i < planeLen; i++) pb.putFloat(planeData[i]);
            synchronized (this) {
                readyIx = ix;
            }
        } finally {
            img.close();
        }
    }

    private static final int MAX_PLANES = 16, MAX_CORNERS = 48;
    private final float[] planeData = new float[MAX_PLANES * (2 + MAX_CORNERS * 2)];
    private int planeLen = 0;
    private final float[] pt = new float[3];

    /** The level surfaces facing up (floor, tables): each its height and outline in the world, into planeData. */
    private int planes() {
        int n = 0;
        planeLen = 0;
        for (Plane pl : session.getAllTrackables(Plane.class)) {
            if (n == MAX_PLANES) break;
            if (pl.getTrackingState() != TrackingState.TRACKING || pl.getSubsumedBy() != null || pl.getType() != Plane.Type.HORIZONTAL_UPWARD_FACING) continue;
            java.nio.FloatBuffer poly = pl.getPolygon();
            int corners = Math.min(poly.remaining() / 2, MAX_CORNERS);
            if (corners < 3) continue;
            Pose c = pl.getCenterPose();
            planeData[planeLen++] = c.ty();
            planeData[planeLen++] = Float.intBitsToFloat(corners);
            // the outline may have more corners than fit: every k-th of them
            int all = poly.remaining() / 2;
            for (int k = 0; k < corners; k++) {
                int j = (int) ((long) k * all / corners);
                float[] w = c.transformPoint(new float[] { poly.get(j * 2), 0, poly.get(j * 2 + 1) });
                planeData[planeLen++] = w[0];
                planeData[planeLen++] = w[2];
            }
            n++;
        }
        return n;
    }

    /** The floor: the lowest level plane ARCore is tracking, at least 0.3 m under the phone (NaN: none yet). */
    private float floor(float camY) {
        float best = Float.NaN;
        for (Plane pl : session.getAllTrackables(Plane.class)) {
            if (pl.getTrackingState() != TrackingState.TRACKING || pl.getSubsumedBy() != null || pl.getType() != Plane.Type.HORIZONTAL_UPWARD_FACING) continue;
            float y = pl.getCenterPose().ty();
            if (y > camY - 0.3f) continue;
            if (Float.isNaN(best) || y < best) best = y;
        }
        return best;
    }

    /** One plane, row by row, into `out` packed tight (whatever its row and pixel strides). */
    private void plane(Image.Plane p, int pw, int ph, byte[] out, int at) {
        ByteBuffer b = p.getBuffer();
        int rs = p.getRowStride(), ps = p.getPixelStride();
        if (ps == 1) {
            for (int y = 0; y < ph; y++) {
                b.position(y * rs);
                b.get(out, at + y * pw, pw);
            }
            return;
        }
        int len = (pw - 1) * ps + 1;
        if (row.length < len) row = new byte[len];
        for (int y = 0; y < ph; y++) {
            b.position(y * rs);
            b.get(row, 0, Math.min(len, b.remaining()));
            int o = at + y * pw;
            for (int x = 0; x < pw; x++) out[o + x] = row[x * ps];
        }
    }
}
