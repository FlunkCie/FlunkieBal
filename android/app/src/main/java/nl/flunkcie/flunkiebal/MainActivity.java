package nl.flunkcie.flunkiebal;

import android.app.Dialog;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.net.Uri;
import android.provider.Settings;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.speech.tts.TextToSpeech;
import android.text.Editable;
import android.text.InputFilter;
import android.text.InputType;
import android.text.TextWatcher;
import android.util.Log;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

/**
 * The game itself is native code (libflunkiebal.so, see src/lib.rs: android_main). This activity
 * sets up the window and does what only Java can do; the game calls the public methods over JNI
 * (src/android.rs), from its own thread.
 */
public class MainActivity extends NativeActivity {
    private static final String TAG = "flunkiebal";
    private final Handler ui = new Handler(Looper.getMainLooper());
    private TextToSpeech tts;
    private volatile boolean ttsReady = false;
    private volatile String insets = "0,0,0,0";
    /** The game is on screen: notifications wait (the game shows invites and messages itself). */
    static volatile boolean looking = false;
    /** What a tapped notification asks for ("room:CODE", "chat:CODE", "update"), for takeOpen. */
    private volatile String open = null;
    /** How an update is going, for updateState. */
    private volatile String update = "";

    @Override
    protected void onCreate(Bundle state) {
        Window w = getWindow();
        w.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        WindowManager.LayoutParams lp = w.getAttributes();
        if (Build.VERSION.SDK_INT >= 28) {
            lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }
        lp.preferredRefreshRate = refreshRate(false);
        w.setAttributes(lp);
        super.onCreate(state);
        hideSystemBars();
        showSplash();
        tts = new TextToSpeech(this, status -> ttsReady = status == TextToSpeech.SUCCESS);
        watchKeyboard();
        opened(getIntent());
        bg.execute(() -> Notes.updated(getApplicationContext()));
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        opened(intent);
    }

    private void opened(Intent i) {
        if (i == null) return;
        String o = i.getStringExtra("open");
        // an invite link (https://game.flunkcie.nl/join/CODE)
        Uri u = Intent.ACTION_VIEW.equals(i.getAction()) ? i.getData() : null;
        if (o == null && u != null && u.getPath() != null && u.getPath().startsWith("/join/")) {
            String code = u.getLastPathSegment();
            if (code != null && code.matches("[A-Za-z0-9]{1,12}")) o = "room:" + code.toUpperCase();
        }
        if (o != null) {
            Log.i(TAG, "opened for " + o);
            open = o;
        }
        if (i.hasExtra(PackageInstaller.EXTRA_STATUS)) installed(i);
    }

    @Override
    protected void onResume() {
        super.onResume();
        looking = true;
        if ("install".equals(arGate)) {
            arInstalled();
        } else if (arCore != null) {
            arCore.resume();
        }
    }

    @Override
    protected void onPause() {
        looking = false;
        if (arCore != null) arCore.pause();
        super.onPause();
    }

    // ---------- AR (src/ar.rs): ARCore, see ArCore ----------
    private static final String CAMERA = "android.permission.CAMERA";
    private static final int ASK_CAMERA = 2;
    private ArCore arCore;
    /** "asking" (the camera permission), "denied", "install" (ARCore being installed), "unsupported", or null: ArCore's own state */
    private volatile String arGate = null;
    private boolean arInstallAsked = false;

    public void arStart() {
        ui.post(() -> {
            if (arCore == null) arCore = new ArCore(this);
            if (checkSelfPermission(CAMERA) != PackageManager.PERMISSION_GRANTED) {
                arGate = "asking";
                requestPermissions(new String[] { CAMERA }, ASK_CAMERA);
                return;
            }
            arInstalled();
        });
    }

    /** ARCore there and up to date (Google Play Services for AR): start; otherwise have the Play Store get it. */
    private void arInstalled() {
        try {
            com.google.ar.core.ArCoreApk.InstallStatus st = com.google.ar.core.ArCoreApk.getInstance().requestInstall(this, !arInstallAsked);
            arInstallAsked = true;
            if (st == com.google.ar.core.ArCoreApk.InstallStatus.INSTALL_REQUESTED) {
                // the Play Store comes up; back in onResume
                arGate = "install";
                return;
            }
            arGate = null;
            arCore.start();
        } catch (com.google.ar.core.exceptions.UnavailableUserDeclinedInstallationException e) {
            arGate = "unsupported";
        } catch (Exception e) {
            Log.w(TAG, "ar: install", e);
            arGate = "unsupported";
        }
    }

    public void arStop() {
        ui.post(() -> {
            arGate = null;
            if (arCore != null) arCore.stop();
        });
    }

    /** "off", "asking", "denied", "install", "unsupported", "starting", "on", "error" */
    public String arState() {
        String g = arGate;
        if (g != null) return g;
        return arCore == null ? "off" : arCore.state;
    }

    /** The newest camera frame since the last call (header and I420, see ArCore), or null. */
    public byte[] arFrame() {
        ArCore c = arCore;
        return c == null ? null : c.take();
    }

    /** Pin the match in ARCore's world (metres), or let it go. */
    public void arAnchor(float x, float y, float z, float yaw) {
        if (arCore != null) arCore.anchor(x, y, z, yaw);
    }

    public void arUnanchor() {
        if (arCore != null) arCore.unanchor();
    }

    // ---------- notifications ----------
    /** Who the background check asks for; see Notes. */
    public void notesAccount(String url, String code, String secret, boolean on) {
        bg.execute(() -> Notes.account(getApplicationContext(), url, code, secret, on));
    }

    private static final String POST = "android.permission.POST_NOTIFICATIONS";

    /**
     * Whether notifications can be shown: "granted"; "ask" (Android 13 and up, the player can still be
     * asked); "blocked" (turned down for good, or switched off in the phone's settings: only there can
     * they be turned on again).
     */
    public String notifyState() {
        android.app.NotificationManager nm = getSystemService(android.app.NotificationManager.class);
        if (nm != null && nm.areNotificationsEnabled()) {
            android.app.NotificationChannel ch = nm.getNotificationChannel(Notes.CH_FRIENDS);
            return ch != null && ch.getImportance() == android.app.NotificationManager.IMPORTANCE_NONE ? "blocked" : "granted";
        }
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(POST) != PackageManager.PERMISSION_GRANTED
                && (!Notes.prefs(this).getBoolean("asked", false) || shouldShowRequestPermissionRationale(POST))) {
            return "ask";
        }
        return "blocked";
    }

    /**
     * Ask for notifications. By itself (`tapped` false) the game asks once, ever; the player switching
     * them on asks again, or opens the phone's notification settings for the game when asking can't.
     */
    public void askNotify(boolean tapped) {
        ui.post(() -> {
            String st = notifyState();
            if (st.equals("ask")) {
                if (!tapped && Notes.prefs(this).getBoolean("asked", false)) return;
                requestPermissions(new String[] { POST }, 1);
            } else if (st.equals("blocked") && tapped) {
                try {
                    startActivity(new Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, getPackageName()));
                } catch (Exception e) {
                    Log.w(TAG, "notification settings", e);
                }
            }
        });
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] perms, int[] res) {
        super.onRequestPermissionsResult(code, perms, res);
        if (code == ASK_CAMERA) {
            if (!"asking".equals(arGate)) return;
            if (res.length > 0 && res[0] == PackageManager.PERMISSION_GRANTED) {
                arInstalled();
            } else {
                arGate = res.length > 0 ? "denied" : null;
            }
            return;
        }
        // an empty answer: the dialog was interrupted, not answered; it may come again
        if (res.length > 0) Notes.prefs(this).edit().putBoolean("asked", true).apply();
        Log.i(TAG, "notifications: " + notifyState());
    }

    /** A note that came in on the game's connection (maybe from its socket's thread, in the background). */
    public void note(long id, int kind, String from, String name, String text, String room) {
        Notes.offer(getApplicationContext(), id, kind, from, name, text, room, looking, false);
    }

    /** The server's newest build, as it came in on the game's connection (from its socket's thread). */
    public void latest(int build) {
        bg.execute(() -> Notes.newBuild(getApplicationContext(), build));
    }

    public String takeOpen() {
        String o = open;
        open = null;
        return o;
    }

    // ---------- updating ----------
    /** The installer's confirmation, while it waits for the player (tapping UPDATE again brings it back). */
    private volatile Intent confirm = null;

    /**
     * The server names `build` as the newest: find out whether the APK at `url` is likely newer than this
     * app (see Updates.offered), for updateState: "check" while looking, then "" or "stale".
     */
    public void updateCheck(String url, int build) {
        Notes.prefs(this).edit().putString("apk", url).apply();
        if (!update.isEmpty() && !update.equals("stale")) return;
        update = "check";
        bg.execute(() -> {
            Context c = getApplicationContext();
            // an APK left from an update that's been installed since
            java.io.File f = Updates.file(c);
            if (f.exists() && Updates.build(c, f) <= Updates.mine(c)) f.delete();
            boolean newer = Updates.offered(c, url, build);
            if (update.equals("check")) update = newer ? "" : "stale";
        });
    }

    /**
     * Get build `build` from `url` and hand it to the system's installer, which asks the player. The APK
     * is downloaded past every cache and checked first: one that's no newer than this app is never
     * installed ("stale"). One that is stays until it's installed, so trying again needs no new download.
     */
    public void update(String url, int build) {
        if (update.startsWith("get:")) return;
        Intent waiting = confirm;
        if (update.equals("install") && waiting != null) {
            try {
                startActivity(waiting.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                return;
            } catch (Exception e) {
                confirm = null;
            }
        }
        if (!getPackageManager().canRequestPackageInstalls()) {
            update = "err:allow FlunkieBal to install apps, then tap again";
            ui.post(() -> {
                try {
                    startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + getPackageName())));
                } catch (Exception e) {
                    Log.w(TAG, "unknown sources settings", e);
                }
            });
            return;
        }
        update = "get:0";
        new Thread(() -> {
            Context c = getApplicationContext();
            PackageInstaller pi = getPackageManager().getPackageInstaller();
            int sid = -1;
            try {
                java.io.File f = Updates.file(c);
                int mine = Updates.mine(c);
                int got = Updates.build(c, f);
                if (got <= mine) {
                    java.io.File part = new java.io.File(c.getCacheDir(), "update.part");
                    java.net.HttpURLConnection h = (java.net.HttpURLConnection) new java.net.URL(Updates.fresh(url, build)).openConnection();
                    h.setUseCaches(false);
                    h.setRequestProperty("Cache-Control", "no-cache");
                    h.setConnectTimeout(15000);
                    h.setReadTimeout(30000);
                    if (h.getResponseCode() != 200) throw new java.io.IOException("the download said " + h.getResponseCode());
                    String tag = Updates.tag(h);
                    long len = h.getContentLengthLong();
                    try (java.io.InputStream in = h.getInputStream(); java.io.OutputStream out = new java.io.FileOutputStream(part)) {
                        byte[] buf = new byte[65536];
                        long n = 0;
                        for (int k; (k = in.read(buf)) > 0; ) {
                            out.write(buf, 0, k);
                            n += k;
                            if (len > 0) update = "get:" + Math.min(99, n * 100 / len);
                        }
                    }
                    if (!part.renameTo(f)) throw new java.io.IOException("no room for the download");
                    got = Updates.build(c, f);
                    if (got < 0) {
                        f.delete();
                        throw new java.io.IOException("the download was damaged, tap to try again");
                    }
                    if (got <= mine) {
                        f.delete();
                        Updates.stale(c, build, tag);
                        update = "stale";
                        return;
                    }
                }
                Log.i(TAG, "update: installing build " + got);
                PackageInstaller.SessionParams sp = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
                sp.setAppPackageName(getPackageName());
                sp.setSize(f.length());
                sid = pi.createSession(sp);
                try (PackageInstaller.Session s = pi.openSession(sid)) {
                    try (java.io.InputStream in = new java.io.FileInputStream(f); java.io.OutputStream out = s.openWrite("flunkiebal.apk", 0, f.length())) {
                        byte[] buf = new byte[65536];
                        for (int k; (k = in.read(buf)) > 0; ) out.write(buf, 0, k);
                        s.fsync(out);
                    }
                    // the answer comes back to this activity (opened → installed)
                    Intent back = new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
                    int mutable = Build.VERSION.SDK_INT >= 31 ? 0x02000000 /* FLAG_MUTABLE */ : 0;
                    android.app.PendingIntent done = android.app.PendingIntent.getActivity(this, 7, back, android.app.PendingIntent.FLAG_UPDATE_CURRENT | mutable);
                    s.commit(done.getIntentSender());
                }
                update = "install";
            } catch (Exception e) {
                Log.w(TAG, "update", e);
                if (sid >= 0) {
                    try { pi.abandonSession(sid); } catch (Exception x) { /* gone already */ }
                }
                update = "err:" + (e.getMessage() == null ? "no connection" : e.getMessage());
            }
        }, "update").start();
    }

    /** The installer's answer: it wants the player to confirm, or it's done (we're replaced then). */
    private void installed(Intent i) {
        int st = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (st == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent c = i.getParcelableExtra(Intent.EXTRA_INTENT);
            confirm = c;
            update = "install";
            if (c != null) {
                try {
                    startActivity(c.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                } catch (Exception e) {
                    confirm = null;
                    update = "err:" + e.getMessage();
                }
            }
        } else if (st == PackageInstaller.STATUS_SUCCESS) {
            confirm = null;
            update = "done";
        } else {
            confirm = null;
            String m = i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
            update = "err:" + (st == PackageInstaller.STATUS_FAILURE_ABORTED ? "cancelled" : m == null ? "the installer said no" : m);
        }
    }

    /**
     * How the update is going: "" (not started), "check" (looking whether the published APK is new),
     * "stale" (it isn't yet), "get:<percent>", "install" (the installer waits for the player), "done",
     * "err:<why>".
     */
    public String updateState() {
        return update;
    }

    // ---------- called by the game ----------
    /** Quick-message voices: the phone's own text-to-speech says the line. */
    public void speak(String text, String lang, float pitch, float rate, float volume) {
        if (!ttsReady || tts == null || text == null) return;
        // the speech service is asked several things: not on the game's thread
        bg.execute(() -> say(text, lang, pitch, rate, volume));
    }

    private void say(String text, String lang, float pitch, float rate, float volume) {
        try {
            java.util.Locale loc = java.util.Locale.forLanguageTag(lang == null ? "en-GB" : lang);
            if (tts.isLanguageAvailable(loc) >= TextToSpeech.LANG_AVAILABLE) tts.setLanguage(loc);
            else tts.setLanguage(java.util.Locale.UK);
            tts.setPitch(Math.max(0.5f, Math.min(2f, pitch)));
            tts.setSpeechRate(Math.max(0.5f, Math.min(2f, rate)));
            Bundle b = new Bundle();
            b.putFloat(TextToSpeech.Engine.KEY_PARAM_VOLUME, Math.max(0f, Math.min(1f, volume)));
            tts.speak(text.length() > 60 ? text.substring(0, 60) : text, TextToSpeech.QUEUE_ADD, b, "qm" + System.nanoTime());
        } catch (Exception e) {
            Log.w(TAG, "speak", e);
        }
    }

    /** Calls into the system (vibrator, speech) go here, off the game's thread: slow on some phones (a hitch on HIT!). */
    private final java.util.concurrent.ExecutorService bg = java.util.concurrent.Executors.newSingleThreadExecutor();
    private Vibrator vibrator;

    public void vibrate(int ms) {
        bg.execute(() -> {
            if (vibrator == null) vibrator = (Vibrator) getSystemService(Context.VIBRATOR_SERVICE);
            Vibrator v = vibrator;
            if (v != null && v.hasVibrator()) v.vibrate(VibrationEffect.createOneShot(Math.max(1, ms), VibrationEffect.DEFAULT_AMPLITUDE));
        });
    }

    /** A 90 or 120 Hz screen has the game draw every frame twice as often, and heats the phone for it:
     *  60 Hz where the screen has it, unless the player asks for the most (graphics settings). */
    private float refreshRate(boolean max) {
        float best = 0f, sixty = 0f;
        for (float hz : getWindowManager().getDefaultDisplay().getSupportedRefreshRates()) {
            best = Math.max(best, hz);
            if (Math.abs(hz - 60f) < 1f) sixty = hz;
        }
        return max || sixty == 0f ? best : sixty;
    }

    public void maxFps(boolean max) {
        ui.post(() -> {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            lp.preferredRefreshRate = refreshRate(max);
            getWindow().setAttributes(lp);
        });
    }

    /** The display cutout (notch, punch hole) as top,right,bottom,left in density-independent pixels. */
    public String insets() {
        ui.post(this::readInsets);
        return insets;
    }

    private void readInsets() {
        try {
            if (Build.VERSION.SDK_INT >= 28) {
                android.view.WindowInsets wi = getWindow().getDecorView().getRootWindowInsets();
                if (wi != null && wi.getDisplayCutout() != null) {
                    android.view.DisplayCutout c = wi.getDisplayCutout();
                    float d = getResources().getDisplayMetrics().density;
                    insets = (c.getSafeInsetTop() / d) + "," + (c.getSafeInsetRight() / d) + "," + (c.getSafeInsetBottom() / d) + "," + (c.getSafeInsetLeft() / d);
                }
            }
        } catch (Exception e) {
            Log.w(TAG, "insets", e);
        }
    }

    /** A code to paste somewhere else. */
    public void copyText(String text) {
        ui.post(() -> {
            try {
                ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
                if (cm != null) cm.setPrimaryClip(ClipData.newPlainText("FlunkieBal", text));
            } catch (Exception e) {
                Log.w(TAG, "copyText", e);
            }
        });
    }

    /** A web page, in the browser (the FlunkCie's site). */
    public void openUrl(String url) {
        ui.post(() -> {
            try {
                startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
            } catch (Exception e) {
                Log.w(TAG, "openUrl", e);
            }
        });
    }

    /** The share sheet (an invite link to a room). */
    public void shareText(String text) {
        ui.post(() -> {
            try {
                Intent i = new Intent(Intent.ACTION_SEND);
                i.setType("text/plain");
                i.putExtra(Intent.EXTRA_TEXT, text);
                startActivity(Intent.createChooser(i, "Invite to FlunkieBal"));
            } catch (Exception e) {
                Log.w(TAG, "shareText", e);
            }
        });
    }

    // ---------- profile picture ----------
    private static final int PICK_PIC = 7301;
    private volatile String picked;

    /** Pick an image for the profile picture: the game asks `takePic` until it's there. */
    public void pickPic() {
        ui.post(() -> {
            try {
                Intent i = new Intent(Intent.ACTION_GET_CONTENT);
                i.setType("image/*");
                i.addCategory(Intent.CATEGORY_OPENABLE);
                startActivityForResult(Intent.createChooser(i, "Profile picture"), PICK_PIC);
            } catch (Exception e) {
                Log.w(TAG, "pickPic", e);
            }
        });
    }

    /** The picked picture, once (`Pics.load`: a base64 PNG), or null. */
    public String takePic() {
        String p = picked;
        picked = null;
        return p;
    }

    @Override
    protected void onActivityResult(int req, int res, Intent data) {
        super.onActivityResult(req, res, data);
        if (req != PICK_PIC || res != RESULT_OK || data == null || data.getData() == null) return;
        Uri uri = data.getData();
        new Thread(() -> {
            try {
                picked = Pics.load(this, uri);
            } catch (Exception e) {
                Log.w(TAG, "profile picture", e);
            }
        }).start();
    }

    public void leave() {
        ui.post(() -> moveTaskToBack(true));
    }

    // ---------- typing ----------
    // The game draws the text field itself (src/ui.rs: text_field, typing_sync), moving the whole screen up
    // until the field is just above the keyboard. What's typed
    // goes into this EditText, which nobody sees: it has the keyboard's input connection, the game reads
    // it every frame (textState). Keys the keyboard sends as key presses (backspace, enter on some
    // keyboards) land in the game's input queue instead; it hands them back here (textKey, textInsert).
    private EditText typer;
    private volatile String typerField = null;
    private volatile String typerText = "";
    private volatile int typerSel = 0;
    /** 0 typing, 1 finished, 2 finished with the keyboard's enter/done, 3 a chat message sent (still typing) */
    private volatile int typerEnd = 0;
    /** The keyboard's height in pixels; -1 where Android doesn't say (before 11). */
    private volatile int imeHeight = Build.VERSION.SDK_INT >= 30 ? 0 : -1;
    private boolean imeShown = false;
    /** The keyboard has been up for the field being typed in now: only then does it going away finish the
     *  field (the last field's keyboard still closing must not end a new one opened right after). */
    private volatile boolean imeSeen = false;

    /** Start typing into this field (see configure), with its text so far. */
    public void startText(String field, String current) {
        typerField = field;
        typerText = current;
        typerSel = current.length();
        typerEnd = 0;
        imeSeen = false;
        ui.post(() -> {
            EditText ed = typer();
            configure(ed, field);
            ed.setText(current);
            ed.setSelection(ed.getText().length());
            ed.requestFocus();
            InputMethodManager im = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (im != null) im.restartInput(ed);
            showKeyboard(ed, field, 0);
        });
    }

    /** Ask for the keyboard until it's there: a field just added (not laid out yet), or the window busy with
     *  the last keyboard going away, can turn the first request down without a word. */
    private void showKeyboard(EditText ed, String field, int tries) {
        if (!field.equals(typerField) || typerEnd != 0) return;
        if (!ed.hasFocus()) ed.requestFocus();
        InputMethodManager im = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
        boolean ok = im != null && im.showSoftInput(ed, 0);
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController c = getWindow().getInsetsController();
            if (c != null) c.show(WindowInsets.Type.ime());
        }
        if (tries >= 8) return;
        ui.postDelayed(() -> {
            boolean up;
            if (Build.VERSION.SDK_INT >= 30) {
                WindowInsets wi = getWindow().getDecorView().getRootWindowInsets();
                up = wi != null && wi.isVisible(WindowInsets.Type.ime());
            } else {
                up = ok;
            }
            if (!up) showKeyboard(ed, field, tries + 1);
        }, 100L + 60L * tries);
    }

    /** The game is done with the field (its own DONE, or a tap elsewhere). */
    public void endText() {
        if (typerEnd == 0) typerEnd = 1;
        ui.post(this::hideKeyboard);
    }

    /** "field\u001fselection\u001fend\u001ftext" while a field is being typed in (end: see typerEnd), null otherwise.
     *  A finished field is reported once more, then forgotten. A chat message sent with the keyboard (end 3)
     *  is reported once with its text, and the field starts again empty, the keyboard still up. */
    public String textState() {
        String f = typerField;
        if (f == null) return null;
        int end = typerEnd;
        String s = f + "\u001f" + typerSel + "\u001f" + end + "\u001f" + typerText;
        if (end == 3) {
            typerEnd = 0;
            textClear();
        } else if (end != 0) {
            typerField = null;
        }
        return s;
    }

    /** Empty the field, keeping the keyboard (a chat message was sent). */
    public void textClear() {
        typerText = "";
        typerSel = 0;
        ui.post(() -> {
            if (typer != null) typer.setText("");
        });
    }

    public int imeHeight() {
        return imeHeight;
    }

    /** A key the keyboard sent as a key press, from the game's input queue. */
    public void textKey(int code) {
        ui.post(() -> {
            if (typer == null || typerField == null) return;
            typer.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, code));
            typer.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, code));
        });
    }

    public void textInsert(String t) {
        ui.post(() -> {
            if (typer == null || typerField == null) return;
            int a = Math.max(0, typer.getSelectionStart()), b = Math.max(0, typer.getSelectionEnd());
            typer.getText().replace(Math.min(a, b), Math.max(a, b), t);
        });
    }

    private void hideKeyboard() {
        if (typer == null) return;
        InputMethodManager im = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
        if (im != null) im.hideSoftInputFromWindow(typer.getWindowToken(), 0);
        typer.clearFocus();
        hideSystemBars();
    }

    private EditText typer() {
        if (typer != null) return typer;
        EditText ed = new EditText(this) {
            @Override
            protected void onSelectionChanged(int start, int end) {
                super.onSelectionChanged(start, end);
                typerSel = Math.max(0, end);
            }
        };
        // there, focusable and taking the keyboard, but a pixel in a corner nobody sees
        ed.setAlpha(0f);
        ed.setCursorVisible(false);
        ed.setBackground(null);
        ed.setTextSize(1f);
        ed.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        addContentView(ed, new FrameLayout.LayoutParams(1, 1));
        ed.addTextChangedListener(new TextWatcher() {
            public void beforeTextChanged(CharSequence c, int a, int b, int d) {}
            public void onTextChanged(CharSequence c, int a, int b, int d) {}
            public void afterTextChanged(Editable e) {
                typerText = e.toString();
            }
        });
        ed.setOnEditorActionListener((v, action, ev) -> {
            String f = typerField;
            if (f == null) return false;
            // a chat's send: the message goes, the keyboard stays for the next one
            if (f.equals("chat") || f.equals("roomchat")) {
                if (typerEnd == 0 && typerText.trim().length() > 0) typerEnd = 3;
                return true;
            }
            // enter/done: the field is finished, as pressing enter on a computer
            if (typerEnd == 0) typerEnd = 2;
            hideKeyboard();
            return true;
        });
        typer = ed;
        return ed;
    }

    /** The keyboard for each of the game's fields (ui.rs: text_field's names). */
    private void configure(EditText ed, String field) {
        ed.setSingleLine(true);
        ed.setImeOptions(EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN);
        switch (field) {
            case "code":
                ed.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
                ed.setFilters(new InputFilter[] { new InputFilter.LengthFilter(4), new InputFilter.AllCaps() });
                break;
            case "friendcode":
                ed.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
                ed.setFilters(new InputFilter[] { new InputFilter.LengthFilter(8), new InputFilter.AllCaps() });
                break;
            case "loginuser":
                ed.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
                ed.setFilters(new InputFilter[] { new InputFilter.LengthFilter(16) });
                break;
            case "loginpass":
                ed.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
                ed.setFilters(new InputFilter[] { new InputFilter.LengthFilter(128) });
                break;
            case "bug":
                ed.setSingleLine(false);
                ed.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
                ed.setFilters(new InputFilter[] { new InputFilter.LengthFilter(1000) });
                break;
            case "chat":
            case "roomchat":
                ed.setImeOptions(EditorInfo.IME_ACTION_SEND | EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN);
                ed.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
                // ROOM_CHAT and MAX_CHAT in proto.rs
                ed.setFilters(new InputFilter[] { new InputFilter.LengthFilter(field.equals("roomchat") ? 120 : 300) });
                break;
            default:
                ed.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_WORDS);
                ed.setFilters(new InputFilter[] { new InputFilter.LengthFilter(16) });
        }
    }

    /** How tall the keyboard is (Android 11 and up), and when it goes away (back) the field is finished. */
    private void watchKeyboard() {
        if (Build.VERSION.SDK_INT < 30) return;
        getWindow().getDecorView().setOnApplyWindowInsetsListener((v, wi) -> {
            boolean shown = wi.isVisible(WindowInsets.Type.ime());
            imeHeight = shown ? wi.getInsets(WindowInsets.Type.ime()).bottom : 0;
            if (shown && typerField != null && typer != null && typer.hasFocus()) imeSeen = true;
            if (imeShown && !shown && imeSeen && typerField != null && typerEnd == 0) {
                typerEnd = 1;
                if (typer != null) typer.clearFocus();
            }
            imeShown = shown;
            return v.onApplyWindowInsets(wi);
        });
    }

    // ---------- the splash ----------
    /** The game draws nothing until its models, renderer and fonts are ready (seconds on a phone), and
     *  the window's surface is the game's: without this it's black until then. A window of its own
     *  over the game, gone at the first real frame (splashDone). Not focusable, so the game keeps input. */
    private Dialog splash;

    private void showSplash() {
        try {
            float dp = getResources().getDisplayMetrics().density;
            LinearLayout col = new LinearLayout(this);
            col.setOrientation(LinearLayout.VERTICAL);
            col.setGravity(Gravity.CENTER);
            ImageView icon = new ImageView(this);
            icon.setImageResource(R.mipmap.ic_launcher_fg);
            col.addView(icon, new LinearLayout.LayoutParams((int) (200 * dp), (int) (200 * dp)));
            TextView name = new TextView(this);
            name.setText("FLUNKIEBAL");
            name.setTextColor(0xFFF2B632);
            name.setTextSize(28);
            name.setLetterSpacing(0.08f);
            name.setTypeface(Typeface.create("sans-serif-condensed", Typeface.BOLD));
            col.addView(name, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT));
            ProgressBar spin = new ProgressBar(this);
            spin.setIndeterminateTintList(android.content.res.ColorStateList.valueOf(0xFFF2B632));
            LinearLayout.LayoutParams sp = new LinearLayout.LayoutParams((int) (36 * dp), (int) (36 * dp));
            sp.topMargin = (int) (28 * dp);
            col.addView(spin, sp);

            Dialog d = new Dialog(this, android.R.style.Theme_Material_NoActionBar_Fullscreen);
            d.setCancelable(false);
            d.setContentView(col);
            Window w = d.getWindow();
            w.setBackgroundDrawable(new ColorDrawable(getColor(R.color.pitch_night)));
            w.setWindowAnimations(0);
            w.addFlags(WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_FULLSCREEN);
            WindowManager.LayoutParams lp = w.getAttributes();
            if (Build.VERSION.SDK_INT >= 28) {
                lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            }
            w.setAttributes(lp);
            hideSystemBars(w);
            d.show();
            splash = d;
        } catch (Exception e) {
            Log.w(TAG, "splash", e);
        }
    }

    /** The game has drawn its first frames: the splash goes. */
    public void splashDone() {
        ui.post(() -> {
            if (splash == null) return;
            try {
                splash.dismiss();
            } catch (Exception e) {
                Log.w(TAG, "splash", e);
            }
            splash = null;
        });
    }

    // ---------- the window ----------
    @SuppressWarnings("deprecation")
    private void hideSystemBars() {
        hideSystemBars(getWindow());
    }

    @SuppressWarnings("deprecation")
    private static void hideSystemBars(Window w) {
        w.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY | View.SYSTEM_UI_FLAG_FULLSCREEN
                | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) hideSystemBars();
    }

    @Override
    protected void onDestroy() {
        if (tts != null) tts.shutdown();
        // The game's loop runs for the life of the process and doesn't end with the activity, and
        // NativeActivity.onDestroy waits for it to: that would freeze us for good on every recreation
        // (a configuration change the manifest doesn't list, say). A clean start instead: Android
        // brings the activity back in a new process if it's still wanted.
        Log.i(TAG, "activity destroyed (finishing=" + isFinishing() + "), ending the process");
        android.os.Process.killProcess(android.os.Process.myPid());
        super.onDestroy();
    }
}
