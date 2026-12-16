package nl.flunkcie.flunkiebal;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.job.JobInfo;
import android.app.job.JobScheduler;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;

/**
 * Notifications for invites and messages from friends. While the game runs they come in on its own
 * connection (MainActivity.note); while it's closed, NotesJob asks the server now and then (a plain
 * HTTP POST to /api/notes, see server/src/main.rs). Either way each note is shown once: the prefs
 * keep the last note id shown, per account.
 */
final class Notes {
    private static final String TAG = "flunkiebal";
    static final String PREFS = "notes";
    static final String CH_FRIENDS = "friends";
    private static final String CH_UPDATES = "updates";
    private static final String CH_NEWS = "news";
    /** The update notification's id: one at a time, gone once the new build runs. */
    private static final int UPDATE_ID = 2;
    private static final int JOB = 1;
    /** Mirrors proto::NOTE_INVITE and NOTE_NEWS. */
    static final int INVITE = 0;
    static final int NEWS = 2;

    private Notes() {}

    static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /** Who to check for (url empty or off: nobody), and the background check on or off with it. */
    static void account(Context c, String url, String code, String secret, boolean on) {
        prefs(c).edit().putString("url", url).putString("code", code).putString("secret", secret).putBoolean("on", on).apply();
        // a background check that can't be set up costs notifications, never the game
        try {
            JobScheduler js = (JobScheduler) c.getSystemService(Context.JOB_SCHEDULER_SERVICE);
            if (js == null) return;
            if (on && !code.isEmpty()) {
                JobInfo job = new JobInfo.Builder(JOB, new ComponentName(c, NotesJob.class))
                        .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                        .setPeriodic(15 * 60 * 1000L)
                        .setPersisted(true)
                        .build();
                js.schedule(job);
            } else {
                js.cancel(JOB);
            }
        } catch (Exception e) {
            Log.w(TAG, "notes job", e);
        }
    }

    /**
     * A note, from the game or the background check: shown if it's new. Invites and messages only while
     * nobody is looking at the game (it shows them itself); news always, so it stays in the shade.
     * `old`: from before this phone checked for the account (a first check), seen without showing.
     */
    static synchronized void offer(Context c, long id, int kind, String from, String name, String text, String room, boolean looking, boolean old) {
        SharedPreferences p = prefs(c);
        String key = "after_" + p.getString("code", "");
        if (id <= p.getLong(key, 0)) return;
        p.edit().putLong(key, id).apply();
        if (old || (looking && kind != NEWS) || !p.getBoolean("on", false)) return;
        if (kind == NEWS) {
            show(c, CH_NEWS, (int) (id % 100000) + 10, name.isEmpty() ? "FlunkieBal" : name, text, "news");
            return;
        }
        String title = kind == INVITE ? name + " invites you" : name;
        String body = kind == INVITE ? "Come play FlunkieBal: match " + room : text;
        String open = kind == INVITE ? "room:" + room : "chat:" + from;
        show(c, CH_FRIENDS, (int) (id % 100000) + 10, title, body, open);
    }

    /**
     * The server names `build` as the newest (on the game's connection, or the background check): once
     * it's really there to download (Updates.offered), say so, unless the game is on screen (it shows its
     * own). Once per installed build: told about one update and not updated, later deploys don't tell
     * again (only the game's own "A new version is out" row does). Runs on a background thread: it may
     * ask the website.
     */
    static synchronized void newBuild(Context c, int build) {
        SharedPreferences p = prefs(c);
        int mine = Updates.mine(c);
        if (build <= mine || p.getInt("update_told", 0) > mine || MainActivity.looking) return;
        if (!Updates.offered(c, p.getString("apk", Updates.APK), build)) return;
        p.edit().putInt("update_told", build).apply();
        Log.i(TAG, "update: build " + build + " is out, told the player");
        show(c, CH_UPDATES, UPDATE_ID, "A fresh FlunkieBal is ready", "New pitch, same beer: tap to update to build " + build + " and keep playing online with everyone.", "update");
    }

    /** This build runs: an update notification for it (or an older one) is old news. */
    static void updated(Context c) {
        try {
            if (prefs(c).getInt("update_told", 0) > Updates.mine(c)) return;
            NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm != null) nm.cancel(UPDATE_ID);
        } catch (Exception e) {
            Log.w(TAG, "notification", e);
        }
    }

    static void show(Context c, String channel, int nid, String title, String body, String open) {
        try {
            NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm == null) return;
            // creating a channel that's there already changes nothing
            nm.createNotificationChannel(new NotificationChannel(CH_FRIENDS, "Invites and messages", NotificationManager.IMPORTANCE_HIGH));
            nm.createNotificationChannel(new NotificationChannel(CH_UPDATES, "New versions", NotificationManager.IMPORTANCE_DEFAULT));
            nm.createNotificationChannel(new NotificationChannel(CH_NEWS, "News from the FlunkCie", NotificationManager.IMPORTANCE_DEFAULT));
            Intent i = new Intent(c, MainActivity.class).putExtra("open", open).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            PendingIntent pi = PendingIntent.getActivity(c, nid, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            Notification n = new Notification.Builder(c, channel)
                    .setSmallIcon(R.mipmap.ic_launcher)
                    .setContentTitle(title)
                    .setContentText(body)
                    .setStyle(new Notification.BigTextStyle().bigText(body))
                    .setContentIntent(pi)
                    .setAutoCancel(true)
                    .build();
            nm.notify(nid, n);
        } catch (Exception e) {
            Log.w(TAG, "notification", e);
        }
    }

    /** The background check: runs on a thread of NotesJob's, with the game closed (or in the background). */
    @SuppressWarnings("deprecation")
    static void check(Context c) {
        SharedPreferences p = prefs(c);
        String url = p.getString("url", ""), code = p.getString("code", ""), secret = p.getString("secret", "");
        if (!p.getBoolean("on", false) || url.isEmpty() || code.isEmpty()) return;
        String key = "after_" + code;
        boolean first = !p.contains(key);
        try {
            JSONObject req = new JSONObject().put("code", code).put("secret", secret).put("after", p.getLong(key, 0));
            HttpURLConnection h = (HttpURLConnection) new URL(url + "/api/notes").openConnection();
            h.setConnectTimeout(10000);
            h.setReadTimeout(10000);
            h.setRequestMethod("POST");
            h.setDoOutput(true);
            h.setRequestProperty("Content-Type", "application/json");
            try (OutputStream o = h.getOutputStream()) {
                o.write(req.toString().getBytes(StandardCharsets.UTF_8));
            }
            if (h.getResponseCode() != 200) {
                Log.i(TAG, "notes check: HTTP " + h.getResponseCode());
                return;
            }
            ByteArrayOutputStream b = new ByteArrayOutputStream();
            try (InputStream in = h.getInputStream()) {
                byte[] buf = new byte[4096];
                for (int n; (n = in.read(buf)) > 0; ) b.write(buf, 0, n);
            }
            JSONObject res = new JSONObject(b.toString("UTF-8"));
            JSONArray notes = res.optJSONArray("notes");
            for (int k = 0; notes != null && k < notes.length(); k++) {
                JSONObject n = notes.getJSONObject(k);
                // a new phone or account: what came before isn't news
                offer(c, n.getLong("id"), n.getInt("kind"), n.optString("from"), n.optString("name"), n.optString("text"), n.optString("room"), MainActivity.looking, first);
            }
            // a new version, once it's really there to download (the server may be ahead of the website)
            newBuild(c, res.optInt("build", 0));
        } catch (Exception e) {
            Log.i(TAG, "notes check failed: " + e);
        }
    }
}
