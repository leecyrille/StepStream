package com.stepstreamgame.stepstream;

import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.system.ErrnoException;
import android.system.Os;
import android.util.Log;
import android.view.WindowManager;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import org.libsdl.app.SDLActivity;
import org.libsdl.app.SDLSurface;

/**
 * Starts StepStream: unpacks the game's files, which it reads as plain files, and tells it
 * where they are.
 *
 * <p>For tests: {@code am start -n com.stepstreamgame.stepstream/.GameActivity --es args
 * "--autoplay" --es env "WGPU_BACKEND=gl" --es size 1280x720}.
 */
public class GameActivity extends SDLActivity {
    private static final String TAG = "StepStream";

    /** The picture's size; the TV's own chip stretches it. */
    private static final int WIDTH = 1280;
    private static final int HEIGHT = 720;

    @Override
    protected void onCreate(Bundle state) {
        try {
            File app = new File(getFilesDir(), "app");
            unpack(app);
            Os.setenv("STEPCRAFT_APP_DIR", app.getPath(), true);
            // A computer can put songs here and read the log, with no permission to ask for.
            File home = getExternalFilesDir(null);
            if (home == null) {
                home = getFilesDir();
            }
            Os.setenv("STEPCRAFT_HOME", home.getPath(), true);
            Os.setenv("HOME", getFilesDir().getPath(), true);
            Os.setenv("TMPDIR", getCacheDir().getPath(), true);
            for (String e : extra("env")) {
                int at = e.indexOf('=');
                if (at > 0) {
                    Os.setenv(e.substring(0, at), e.substring(at + 1), true);
                }
            }
        } catch (IOException | ErrnoException e) {
            Log.e(TAG, "the game's files", e);
        }
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    @Override
    protected String[] getLibraries() {
        return new String[] {"SDL3", "main"};
    }

    @Override
    protected String[] getArguments() {
        // SDL puts a program's name before them.
        return extra("args").toArray(new String[0]);
    }

    @Override
    protected SDLSurface createSDLSurface(Context context) {
        SDLSurface surface = super.createSDLSurface(context);
        int w = WIDTH;
        int h = HEIGHT;
        List<String> size = extra("size");
        if (!size.isEmpty()) {
            String[] wh = size.get(0).split("x");
            w = Integer.parseInt(wh[0]);
            h = Integer.parseInt(wh[1]);
        }
        surface.getHolder().setFixedSize(w, h);
        return surface;
    }

    /**
     * Home closes the game: Android takes its window away then, and the game doesn't make a
     * second one yet. It isn't made to start twice in one process either, so that ends too.
     */
    @Override
    protected void onStop() {
        super.onStop();
        finishAndRemoveTask();
        System.exit(0);
    }

    private List<String> extra(String name) {
        Intent i = getIntent();
        String s = i == null ? null : i.getStringExtra(name);
        List<String> words = new ArrayList<>();
        if (s != null && !s.trim().isEmpty()) {
            Collections.addAll(words, s.trim().split("\\s+"));
        }
        return words;
    }

    /** Once per installed version. */
    private void unpack(File app) throws IOException {
        String version;
        try {
            PackageInfo p = getPackageManager().getPackageInfo(getPackageName(), 0);
            version = p.versionName + " " + p.lastUpdateTime;
        } catch (PackageManager.NameNotFoundException e) {
            throw new IOException(e);
        }
        File done = new File(app, "unpacked-" + version.replace(' ', '-'));
        if (done.exists()) {
            return;
        }
        delete(app);
        copy("game", app);
        if (!done.createNewFile()) {
            throw new IOException("can't write " + done);
        }
    }

    private void copy(String from, File to) throws IOException {
        String[] inside = getAssets().list(from);
        if (inside != null && inside.length > 0) {
            if (!to.isDirectory() && !to.mkdirs()) {
                throw new IOException("can't make " + to);
            }
            for (String name : inside) {
                copy(from + "/" + name, new File(to, name));
            }
            return;
        }
        byte[] buffer = new byte[1 << 16];
        try (InputStream in = getAssets().open(from);
                OutputStream out = new FileOutputStream(to)) {
            for (int n = in.read(buffer); n > 0; n = in.read(buffer)) {
                out.write(buffer, 0, n);
            }
        }
    }

    private static void delete(File f) {
        File[] inside = f.listFiles();
        if (inside != null) {
            for (File g : inside) {
                delete(g);
            }
        }
        f.delete();
    }
}
