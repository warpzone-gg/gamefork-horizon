package gg.warpzone.horizon;

// Warpzone fork: starts the game again with a new intent (HorizonActivity.onNewIntent). Runs
// in its own process (":restart"): the game's process can build its native event loop only
// once, so the new intent needs a new process. Waits until the old one has saved and ended
// (killed after 20 s), then starts HorizonActivity with the intent and ends itself.

import android.app.Activity;
import android.app.ActivityManager;
import android.content.Intent;
import android.os.Bundle;
import java.io.File;

public class RestartActivity extends Activity {
    static final String PID = "gg.warpzone.horizon.restart.pid";
    static final String NEXT = "gg.warpzone.horizon.restart.next";

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        final int pid = getIntent().getIntExtra(PID, 0);
        final Intent next = getIntent().getParcelableExtra(NEXT);
        new Thread(() -> {
            long until = System.currentTimeMillis() + 20000;
            // Until the system, not only /proc, knows the old process is gone: a start
            // before that goes to the dying process and is lost.
            while (pid > 0 && (new File("/proc/" + pid).exists() || listed(pid))) {
                if (System.currentTimeMillis() > until) {
                    android.os.Process.killProcess(pid);
                    until = Long.MAX_VALUE;
                }
                try {
                    Thread.sleep(100);
                } catch (InterruptedException e) {
                    break;
                }
            }
            runOnUiThread(() -> {
                Intent start = next != null ? new Intent(next) : new Intent();
                start.setClass(this, HorizonActivity.class);
                start.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK);
                startActivity(start);
                finish();
                overridePendingTransition(0, 0);
                android.os.Process.killProcess(android.os.Process.myPid());
            });
        }, "restart").start();
    }

    private boolean listed(int pid) {
        ActivityManager am = (ActivityManager) getSystemService(ACTIVITY_SERVICE);
        java.util.List<ActivityManager.RunningAppProcessInfo> all = am.getRunningAppProcesses();
        if (all == null) return false;
        for (ActivityManager.RunningAppProcessInfo p : all) {
            if (p.pid == pid) return true;
        }
        return false;
    }
}
