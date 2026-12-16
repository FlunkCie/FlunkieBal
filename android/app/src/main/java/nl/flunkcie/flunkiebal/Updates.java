package nl.flunkcie.flunkiebal;

import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.PackageInfo;
import android.os.Build;
import android.util.Log;

import java.io.File;
import java.net.HttpURLConnection;
import java.net.URL;

/**
 * What's known about the APK on the website. The server names the newest build (proto::APP_BUILD), but
 * the APK is published separately and may not be that build yet, and Cloudflare and the phone may hand
 * out a copy of the last one for hours. So every request asks past the caches, a downloaded APK is
 * checked before it goes to the installer, and an APK that turned out to be no newer than this app is
 * remembered (with what it looked like), so the game never offers the same old one twice.
 */
final class Updates {
    private static final String TAG = "flunkiebal";
    /** Mirrors proto::APK_URL, for the background check before the game has said where the APK is. */
    static final String APK = "https://flunkcie.nl/downloads/flunkiebal.apk";

    private Updates() {}

    static int mine(Context c) {
        try {
            PackageInfo pi = c.getPackageManager().getPackageInfo(c.getPackageName(), 0);
            return Build.VERSION.SDK_INT >= 28 ? (int) pi.getLongVersionCode() : pi.versionCode;
        } catch (Exception e) {
            return 0;
        }
    }

    /** Where a downloaded APK waits for the installer (and for another try, if that was cancelled). */
    static File file(Context c) {
        return new File(c.getCacheDir(), "update.apk");
    }

    /** The APK's address with the build asked for: no cache has a copy under that name. */
    static String fresh(String url, int build) {
        return url + (url.contains("?") ? "&" : "?") + "build=" + build;
    }

    /** The build of a downloaded APK of this app; -1 when it isn't one. */
    @SuppressWarnings("deprecation")
    static int build(Context c, File f) {
        if (!f.exists()) return -1;
        PackageInfo pi = c.getPackageManager().getPackageArchiveInfo(f.getPath(), 0);
        if (pi == null || !c.getPackageName().equals(pi.packageName)) return -1;
        return Build.VERSION.SDK_INT >= 28 ? (int) pi.getLongVersionCode() : pi.versionCode;
    }

    /** The published APK as it looks from outside: ETag, size and date. */
    static String tag(HttpURLConnection h) {
        return h.getHeaderField("ETag") + "|" + h.getContentLengthLong() + "|" + h.getLastModified();
    }

    /** The APK published as `tag` is no newer than this app, though the server named `build`. */
    static void stale(Context c, int build, String tag) {
        Notes.prefs(c).edit().putInt("stale", build).putString("stale_tag", tag).apply();
        Log.i(TAG, "update: the published APK isn't build " + build + " yet");
    }

    /**
     * Whether the APK on the website may well be newer than this app, now that the server names `build`
     * (a HEAD request, on a thread of the caller's). No when it's the one already found to be no newer,
     * or when it was published before this app was installed (then it's this one, or older). Yes when
     * unsure: the download checks again.
     */
    static boolean offered(Context c, String url, int build) {
        if (build <= mine(c) || url.isEmpty()) return false;
        try {
            HttpURLConnection h = (HttpURLConnection) new URL(fresh(url, build)).openConnection();
            h.setRequestMethod("HEAD");
            h.setUseCaches(false);
            h.setRequestProperty("Cache-Control", "no-cache");
            h.setConnectTimeout(10000);
            h.setReadTimeout(10000);
            if (h.getResponseCode() != 200) return true;
            String tag = tag(h);
            long published = h.getLastModified();
            h.disconnect();
            SharedPreferences p = Notes.prefs(c);
            if (p.getInt("stale", 0) == build && tag.equals(p.getString("stale_tag", ""))) return false;
            long installed = c.getPackageManager().getPackageInfo(c.getPackageName(), 0).lastUpdateTime;
            return published <= 0 || published > installed;
        } catch (Exception e) {
            Log.i(TAG, "update check failed: " + e);
            return true;
        }
    }
}
