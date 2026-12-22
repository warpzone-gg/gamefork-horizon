// Warpzone fork: Horizon's Android activity. The game is native (libhorizon_android.so,
// crates/horizon-android); this only makes the window behave like a game app's.
package gg.warpzone.horizon;

import android.app.Dialog;
import android.app.NativeActivity;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.view.Gravity;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;

public class HorizonActivity extends NativeActivity {
    // Warpzone fork: the game builds its renderer for seconds before its first frame, and the
    // native window stays black meanwhile. This overlay is its own window, drawn and animated
    // by the UI thread, which the native thread does not block; the game removes it once its
    // first frame is on the screen (hideLoading, called through JNI).
    private Dialog loading;
    // Warpzone fork: the overlay's views, for showMessage.
    private TextView loadingTitle, loadingText;
    private ProgressBar loadingBar;
    // The launcher's player this process started as (warpzone.identity).
    private String identity;
    // Warpzone fork: and the launcher's players then (warpzone.players, launcher 0.3.26+).
    private String players;

    @Override
    protected void onCreate(Bundle state) {
        // Before super.onCreate: that starts android_main, which reports what this leaves.
        noteNativeCrash();
        super.onCreate(state);
        identity = getIntent().getStringExtra("warpzone.identity");
        players = getIntent().getStringExtra("warpzone.players");
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        immersive();
        showLoading();
    }

    // Warpzone fork: a native crash (SIGSEGV in a GPU driver, a stack overflow) kills the
    // process before any handler of ours runs. Android keeps the reason: the newest abnormal
    // one not seen yet (`abnormal`) goes to files/native-crash.txt, which android_main
    // reports and removes.
    private void noteNativeCrash() {
        if (Build.VERSION.SDK_INT < 30) return;
        try {
            android.app.ActivityManager am = getSystemService(android.app.ActivityManager.class);
            android.content.SharedPreferences prefs = getSharedPreferences("crash", MODE_PRIVATE);
            long seen = prefs.getLong("seen", 0);
            long newest = seen;
            android.app.ApplicationExitInfo crash = null;
            for (android.app.ApplicationExitInfo info
                    : am.getHistoricalProcessExitReasons(getPackageName(), 0, 8)) {
                if (info.getTimestamp() <= seen) continue;
                newest = Math.max(newest, info.getTimestamp());
                if (abnormal(info)
                        && (crash == null || info.getTimestamp() > crash.getTimestamp())) {
                    crash = info;
                }
            }
            prefs.edit().putLong("seen", newest).apply();
            // Only reasons from after the first start of this install count (seen == 0 then).
            if (crash == null || seen == 0) return;
            StringBuilder text = new StringBuilder();
            text.append("device: ").append(Build.MANUFACTURER).append(' ').append(Build.MODEL)
                .append(", Android ").append(Build.VERSION.RELEASE)
                .append(", ").append(Build.HARDWARE).append('\n');
            text.append("reason: ").append(crash.getReason())
                .append(" (5 native crash, 4 crash, 6 ANR, 3 low memory, 7 init failure)")
                .append(", importance ").append(crash.getImportance())
                .append(", pss ").append(crash.getPss()).append(" kB")
                .append(", rss ").append(crash.getRss()).append(" kB\n");
            text.append("description: ").append(crash.getDescription()).append('\n');
            // The tombstone (a protobuf from Android 12): its readable strings name the
            // signal, the cause and the backtrace's libraries.
            java.io.InputStream trace = crash.getTraceInputStream();
            if (trace != null) {
                byte[] buf = new byte[256 * 1024];
                int len = 0, n;
                while (len < buf.length && (n = trace.read(buf, len, buf.length - len)) > 0) len += n;
                trace.close();
                StringBuilder run = new StringBuilder();
                for (int i = 0; i < len && text.length() < 5000; i++) {
                    char c = (char) (buf[i] & 0xff);
                    if (c >= 0x20 && c < 0x7f) { run.append(c); continue; }
                    if (run.length() >= 8) text.append(run).append('\n');
                    run.setLength(0);
                }
            }
            java.io.FileOutputStream out = new java.io.FileOutputStream(
                new java.io.File(getFilesDir(), "native-crash.txt"));
            out.write(text.toString().getBytes("UTF-8"));
            out.close();
        } catch (Throwable e) {
            // Reporting is best effort; the game starts anyway.
        }
    }

    // Warpzone fork: an end the player did not choose (2026-11-28: a black screen on the
    // phone after other big games): crashes, ANRs, and a kill for memory while on screen.
    @android.annotation.TargetApi(30)
    private static boolean abnormal(android.app.ApplicationExitInfo info) {
        switch (info.getReason()) {
            case android.app.ApplicationExitInfo.REASON_CRASH_NATIVE:
            case android.app.ApplicationExitInfo.REASON_CRASH:
            case android.app.ApplicationExitInfo.REASON_ANR:
            case android.app.ApplicationExitInfo.REASON_INITIALIZATION_FAILURE:
                return true;
            case android.app.ApplicationExitInfo.REASON_LOW_MEMORY:
                return info.getImportance()
                    <= android.app.ActivityManager.RunningAppProcessInfo.IMPORTANCE_VISIBLE;
            default:
                return false;
        }
    }

    private void showLoading() {
        float dp = getResources().getDisplayMetrics().density;
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setGravity(Gravity.CENTER_HORIZONTAL);

        ImageView icon = new ImageView(this);
        icon.setImageResource(res("mipmap", "ic_launcher"));
        column.addView(icon, new LinearLayout.LayoutParams((int) (112 * dp), (int) (112 * dp)));

        TextView title = new TextView(this);
        title.setText(res("string", "app_name"));
        title.setTextColor(Color.WHITE);
        title.setTextSize(30);
        title.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        title.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams under = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        under.topMargin = (int) (16 * dp);
        column.addView(title, under);

        ProgressBar bar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        bar.setIndeterminate(true);
        bar.setIndeterminateTintList(android.content.res.ColorStateList.valueOf(0xFF5D9C3F));
        LinearLayout.LayoutParams barAt = new LinearLayout.LayoutParams(
            (int) (240 * dp), (int) (8 * dp));
        barAt.topMargin = (int) (28 * dp);
        column.addView(bar, barAt);

        TextView text = new TextView(this);
        text.setText(res("string", "loading"));
        text.setTextColor(0xFFB8BDB5);
        text.setTextSize(16);
        LinearLayout.LayoutParams textAt = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        textAt.topMargin = (int) (12 * dp);
        column.addView(text, textAt);
        loadingTitle = title;
        loadingText = text;
        loadingBar = bar;

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(0xFF171A16);
        root.addView(column, new FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER));

        Dialog d = new Dialog(this, android.R.style.Theme_Material_NoActionBar_Fullscreen);
        d.setCancelable(false);
        d.setContentView(root);
        android.view.Window w = d.getWindow();
        if (w != null) {
            w.setBackgroundDrawable(new ColorDrawable(0xFF171A16));
            w.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
            // Touches and keys stay the game's; the overlay only covers the window.
            w.addFlags(WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                | WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            w.setWindowAnimations(0);
            if (Build.VERSION.SDK_INT >= 28) {
                w.getAttributes().layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            }
            immersive(w);
        }
        try {
            d.show();
            loading = d;
        } catch (RuntimeException e) {
            loading = null;
        }
    }

    // The build compiles no R class (build.sh): resources by name.
    private int res(String type, String name) {
        return getResources().getIdentifier(name, type, getPackageName());
    }

    // Called by the game (any thread) once its first frame is presented.
    public void hideLoading() {
        runOnUiThread(() -> {
            if (loading != null) {
                try {
                    loading.dismiss();
                } catch (RuntimeException ignored) {
                }
                loading = null;
            }
        });
    }

    // Warpzone fork: the game cannot draw its own screen before it starts (no GPU surface):
    // the overlay says what it would have said (no game files...) instead of loading for ever.
    public void showMessage(final String heading, final String body) {
        runOnUiThread(() -> {
            if (loading == null || loadingText == null) return;
            loadingTitle.setText(heading);
            loadingTitle.setTextSize(22);
            loadingBar.setVisibility(View.GONE);
            loadingText.setText(body);
            loadingText.setMaxWidth((int) (560 * getResources().getDisplayMetrics().density));
        });
    }

    @Override
    protected void onDestroy() {
        if (loading != null) {
            try {
                loading.dismiss();
            } catch (RuntimeException ignored) {
            }
            loading = null;
        }
        super.onDestroy();
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) immersive();
    }

    // The native side reads getIntent() when it starts; keep the newest one there.
    // Warpzone fork: an intent that asks for something the running game cannot take over (the
    // launcher's arguments: a room, hosting, another player; another key; a game-files zip)
    // starts the game again with it. The game quits as on SIGTERM (it saves the world first),
    // RestartActivity, in its own process, waits for that and starts it with the new intent.
    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (!wantsRestart(intent)) return;
        Intent again = new Intent(this, RestartActivity.class);
        again.putExtra(RestartActivity.PID, android.os.Process.myPid());
        again.putExtra(RestartActivity.NEXT, intent);
        startActivity(again);
        android.os.Process.sendSignal(android.os.Process.myPid(), 15);
        finish();
    }

    private boolean wantsRestart(Intent intent) {
        String[] args = intent.getStringArrayExtra("warpzone.args");
        if (args != null && args.length > 0) return true;
        String key = intent.getStringExtra("warpzone.identity");
        if (key != null && !key.isEmpty() && !key.equals(identity)) return true;
        // Warpzone fork: players added, renamed or removed in the launcher: adopted again.
        String list = intent.getStringExtra("warpzone.players");
        if (list != null && !list.isEmpty() && !list.equals(players)) return true;
        return intent.getData() != null || Intent.ACTION_SEND.equals(intent.getAction());
    }

    private void immersive() {
        immersive(getWindow());
    }

    @SuppressWarnings("deprecation")
    private static void immersive(android.view.Window window) {
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController c = window.getInsetsController();
            if (c != null) {
                c.hide(WindowInsets.Type.systemBars());
                c.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            }
        } else {
            window.getDecorView().setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY | View.SYSTEM_UI_FLAG_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
        }
    }
}
