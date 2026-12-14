package io.github.dkane00.tabletdisplay;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.Rect;
import android.media.MediaCodec;
import android.media.MediaFormat;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.DisplayMetrics;
import android.util.Log;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.io.DataInputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.ByteBuffer;

/**
 * Shows the PC's screen and sends finger touches back.
 *
 * The PC side ("tablet-display") reaches this app over the USB cable through
 * `adb reverse`, so this app simply connects to 127.0.0.1 on the tablet.
 * Wire format is described in linux/src/session.rs.
 */
public class MainActivity extends Activity implements SurfaceHolder.Callback {
    private static final String TAG = "TabletDisplay";
    private static final int PORT = 27270;

    private FrameLayout root;
    private SurfaceView video;
    private LinearLayout status;
    private boolean settingsOpen;
    private boolean hintShown;
    /** Three fingers: double tap = Settings, swipe sideways = mirror another monitor, up/down = keyboard. */
    private ThreeFingerGesture threeFingers;
    private Toast noteToast;

    /** Web page mode; hidden while the PC's screen is shown. */
    private WebScreen web;

    private KeyboardView keyboard;
    private boolean keyboardShown;
    /** Shown because a text field was tapped (only then may the PC hide it). */
    private boolean keyboardAuto;
    private int keyboardHeight;
    /** Where the last finger landed, in screen pixels from the top. */
    private float lastTapY;

    private volatile Surface surface;
    private volatile Link link;
    private volatile boolean resumed;
    private int videoW = 16, videoH = 9;

    /** Touches are written to the PC from here, never on the UI thread. */
    private HandlerThread sendThread;
    private Handler sendHandler;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);

        float dp = getResources().getDisplayMetrics().density;
        threeFingers = new ThreeFingerGesture(30 * dp, 80 * dp);

        root = new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);

        video = new SurfaceView(this);
        video.getHolder().addCallback(this);
        video.setOnTouchListener((v, ev) -> {
            sendTouches(ev, v.getWidth(), v.getHeight());
            return true;
        });
        root.addView(video, new FrameLayout.LayoutParams(1, 1, Gravity.CENTER));

        web = new WebScreen(this, this::openSettings);
        root.addView(web, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));

        // Shown while there is no picture: what to do, and a Settings button.
        status = new LinearLayout(this);
        status.setOrientation(LinearLayout.VERTICAL);
        status.setGravity(Gravity.CENTER);
        status.setBackgroundColor(Color.BLACK);
        TextView waiting = new TextView(this);
        waiting.setText(R.string.waiting);
        waiting.setTextColor(0xFFCCCCCC);
        waiting.setTextSize(22);
        waiting.setGravity(Gravity.CENTER);
        status.addView(waiting);
        Button gear = new Button(this);
        gear.setText("⚙  Settings");
        gear.setTextSize(20);
        gear.setOnClickListener(v -> openSettings());
        LinearLayout.LayoutParams glp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        glp.topMargin = (int) (32 * getResources().getDisplayMetrics().density);
        status.addView(gear, glp);
        root.addView(status, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));

        root.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> {
            if (r - l != or - ol || b - t != ob - ot) layoutVideo();
        });
        keyboard = new KeyboardView(this, this::sendText);
        root.addView(keyboard, new FrameLayout.LayoutParams(1, 1));
        // The keyboard covers the picture instead of squeezing it; panKeyboard moves it up.
        getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING);
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            root.setOnApplyWindowInsetsListener((v, insets) -> {
                boolean shown = insets.isVisible(WindowInsets.Type.ime());
                // Closed by the user's own "hide" button: no longer ours to manage.
                if (keyboardShown && !shown) keyboardAuto = false;
                keyboardShown = shown;
                keyboardHeight = insets.getInsets(WindowInsets.Type.ime()).bottom;
                panKeyboard();
                // A web page shrinks instead, and scrolls to its own text field.
                web.setPadding(0, 0, 0, keyboardShown ? keyboardHeight : 0);
                return insets;
            });
        }
        setContentView(root);

        sendThread = new HandlerThread("touch-send");
        sendThread.start();
        sendHandler = new Handler(sendThread.getLooper());
    }

    @Override
    protected void onResume() {
        super.onResume();
        resumed = true;
        web.resume();
        hideSystemBars();
        startLinkIfReady();
    }

    @Override
    protected void onPause() {
        super.onPause();
        resumed = false;
        web.pause();
        // Leaving the app stops the stream, so the PC stops capturing.
        stopLink();
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        stopLink();
        web.destroy();
        sendThread.quitSafely();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) hideSystemBars();
    }

    /** Back opens Settings instead of closing the app ("Close app" is in Settings). */
    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (web.showing() && web.back()) return;
        openSettings();
    }

    private void openSettings() {
        if (settingsOpen) return;
        settingsOpen = true;
        SettingsDialog.show(this, () -> {
            // New settings take effect on a fresh connection.
            stopLink();
            startLinkIfReady();
        }, this::finish);
        // Clear the flag when the dialog goes away (any button or outside tap).
        root.postDelayed(new Runnable() {
            @Override
            public void run() {
                if (hasWindowFocus()) {
                    settingsOpen = false;
                    hideSystemBars();
                } else {
                    root.postDelayed(this, 300);
                }
            }
        }, 300);
    }

    private void hideSystemBars() {
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController c = getWindow().getInsetsController();
            if (c != null) {
                c.hide(WindowInsets.Type.systemBars());
                c.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            }
        } else {
            getWindow().getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
        }
    }

    /** Size the picture to fill the screen without stretching it. */
    private void layoutVideo() {
        int rw = root.getWidth(), rh = root.getHeight();
        if (rw == 0 || rh == 0) return;
        int w = rw, h = (int) ((long) rw * videoH / videoW);
        if (h > rh) {
            h = rh;
            w = (int) ((long) rh * videoW / videoH);
        }
        FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) video.getLayoutParams();
        if (lp.width != w || lp.height != h) {
            lp.width = w;
            lp.height = h;
            video.setLayoutParams(lp);
        }
    }

    // ---- surface (where decoded video is drawn) ----

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        surface = holder.getSurface();
        startLinkIfReady();
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) { }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        stopLink();
        surface = null;
    }

    private synchronized void startLinkIfReady() {
        if (link == null && surface != null && resumed) {
            link = new Link(surface);
            link.start();
        }
    }

    private synchronized void stopLink() {
        if (link != null) {
            link.shutdown();
            // Wait briefly so the decoder lets go of the surface before it goes away.
            try { link.join(1000); } catch (InterruptedException ignored) { }
            link = null;
        }
        if (keyboardShown) hideKeyboard();
        showStatus(true);
    }

    private void showStatus(boolean show) {
        runOnUiThread(() -> status.setVisibility(show ? View.VISIBLE : View.GONE));
    }

    // ---- web page mode ----

    /** The PC's INFO message says whether to show a web page, and which. */
    private void showWebMode(String info) {
        if (stoppedLink()) return;
        String mode = "", load = "", address = "";
        for (String line : info.split("\n")) {
            if (line.startsWith("mode=")) mode = line.substring(5);
            else if (line.startsWith("web_load=")) load = line.substring(9);
            else if (line.startsWith("web_address=")) address = line.substring(12);
        }
        if (!mode.equals("web") || load.isEmpty()) {
            web.hide();
            return;
        }
        if (keyboardShown && keyboardAuto) hideKeyboard();
        web.show(load, address, SettingsDialog.showAddressBar(this));
        showStatus(false);
    }

    private synchronized boolean stoppedLink() {
        return link == null;
    }

    // ---- keyboard ----

    private void showKeyboard(boolean auto) {
        if (!keyboardShown) keyboardAuto = auto;
        else if (!auto) keyboardAuto = false;
        keyboard.show();
        if (Build.VERSION.SDK_INT < 30) { // no way to ask: assume half the screen
            keyboardShown = true;
            keyboardHeight = root.getHeight() / 2;
        }
        panKeyboard();
    }

    private void hideKeyboard() {
        keyboard.hide();
        keyboardAuto = false;
        if (Build.VERSION.SDK_INT < 30) keyboardShown = false;
        panKeyboard();
    }

    /** Moves the picture up if the keyboard would cover the spot that was tapped. */
    private void panKeyboard() {
        float shift = 0;
        if (keyboardShown && keyboardHeight > 0) {
            float free = root.getHeight() - keyboardHeight;
            if (lastTapY > free * 0.8f) shift = Math.min(keyboardHeight, lastTapY - free * 0.6f);
        }
        video.setTranslationY(-shift);
    }

    private void sendText(String keys) {
        byte[] text = keys.getBytes(java.nio.charset.StandardCharsets.UTF_8);
        int len = Math.min(text.length, 4000);
        byte[] msg = new byte[3 + len];
        msg[0] = 3; // TEXT
        msg[1] = (byte) (len >> 8);
        msg[2] = (byte) len;
        System.arraycopy(text, 0, msg, 3, len);
        sendFingers(msg, msg.length);
    }

    // ---- touches ----

    private void sendTouches(MotionEvent ev, int w, int h) {
        int action = ev.getActionMasked();
        // Once a third finger lands, tell the PC every finger lifted and keep
        // the rest of this gesture to ourselves.
        if (action == MotionEvent.ACTION_DOWN) {
            threeFingers.start(ev.getEventTime());
            lastTapY = video.getTop() + ev.getY();
        }
        boolean wasThree = threeFingers.active();
        if (action == MotionEvent.ACTION_POINTER_DOWN || action == MotionEvent.ACTION_MOVE) {
            int count = ev.getPointerCount();
            float x = 0, y = 0;
            for (int i = 0; i < count; i++) {
                x += ev.getX(i) / count;
                y += ev.getY(i) / count;
            }
            onGesture(threeFingers.update(count, x, y));
        }
        if (threeFingers.active()) {
            if (!wasThree) sendFingers(new byte[]{1, 0, 1, 0}, 4); // TOUCH, length 1, no fingers
            if (action == MotionEvent.ACTION_UP) onGesture(threeFingers.end(ev.getEventTime()));
            if (action == MotionEvent.ACTION_CANCEL) threeFingers.cancel();
            return;
        }
        // An ordinary touch in between breaks up a double tap.
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) threeFingers.cancel();
        Link l = link;
        if (l == null || w <= 0 || h <= 0) return;
        int lifted = (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP)
                ? ev.getActionIndex() : -1;
        int n = action == MotionEvent.ACTION_CANCEL ? 0 : ev.getPointerCount();
        int count = 0;
        byte[] msg = new byte[4 + n * 5];
        int o = 4;
        for (int i = 0; i < n; i++) {
            if (i == lifted) continue;
            int x = clamp((int) (ev.getX(i) * 65535f / w));
            int y = clamp((int) (ev.getY(i) * 65535f / h));
            msg[o++] = (byte) ev.getPointerId(i);
            msg[o++] = (byte) (x >> 8);
            msg[o++] = (byte) x;
            msg[o++] = (byte) (y >> 8);
            msg[o++] = (byte) y;
            count++;
        }
        int len = 1 + count * 5;
        msg[0] = 1; // TOUCH
        msg[1] = (byte) (len >> 8);
        msg[2] = (byte) len;
        msg[3] = (byte) count;
        sendFingers(msg, 3 + len);
    }

    private void onGesture(ThreeFingerGesture.Result result) {
        switch (result) {
            case DOUBLE_TAP:
                openSettings();
                break;
            // Like turning a page: swiping left brings in the monitor on the right.
            case SWIPE_LEFT:
                sendFingers(new byte[]{2, 0, 1, 1}, 4); // SWITCH, length 1, next
                break;
            case SWIPE_RIGHT:
                sendFingers(new byte[]{2, 0, 1, 0}, 4); // SWITCH, length 1, previous
                break;
            case SWIPE_UP:
                showKeyboard(false);
                break;
            case SWIPE_DOWN:
                hideKeyboard();
                break;
            default:
                break;
        }
    }

    private void sendFingers(byte[] msg, int total) {
        Link l = link;
        if (l == null) return;
        sendHandler.post(() -> l.write(msg, total));
    }

    private static int clamp(int v) {
        return v < 0 ? 0 : Math.min(v, 65535);
    }

    // ---- connection + decoder ----

    private class Link extends Thread {
        private final Surface target;
        private volatile boolean stopped;
        private volatile Socket socket;
        private volatile OutputStream out;
        private MediaCodec codec;
        private Thread drain;

        Link(Surface target) {
            super("pc-link");
            this.target = target;
        }

        void shutdown() {
            stopped = true;
            closeSocket();
            interrupt();
        }

        private void closeSocket() {
            Socket s = socket;
            if (s != null) {
                try { s.close(); } catch (IOException ignored) { }
            }
        }

        void write(byte[] data, int len) {
            OutputStream o = out;
            if (o == null) return;
            try {
                o.write(data, 0, len);
            } catch (IOException e) {
                closeSocket(); // reader notices and reconnects
            }
        }

        @Override
        public void run() {
            while (!stopped) {
                try {
                    session();
                } catch (Exception e) {
                    if (!stopped) Log.i(TAG, "link: " + e);
                } finally {
                    out = null;
                    closeSocket();
                    releaseCodec();
                    if (!stopped) showStatus(true);
                }
                if (stopped) break;
                try { Thread.sleep(1000); } catch (InterruptedException e) { break; }
            }
        }

        private void session() throws IOException {
            Socket s = new Socket();
            socket = s;
            s.setTcpNoDelay(true);
            s.connect(new InetSocketAddress("127.0.0.1", PORT), 1000);
            // adb reverse accepts the connection even when the PC program is
            // not running; we only know it is real once data arrives.
            DataInputStream in = new DataInputStream(new java.io.BufferedInputStream(s.getInputStream(), 256 * 1024));
            OutputStream o = s.getOutputStream();
            o.write(hello());
            o.flush();
            out = o;

            byte[] buf = new byte[512 * 1024];
            while (!stopped) {
                int type = in.readUnsignedByte();
                int len = in.readInt();
                if (len < 0 || len > 32 * 1024 * 1024) throw new IOException("bad length " + len);
                if (buf.length < len) buf = new byte[len + 64 * 1024];
                in.readFully(buf, 0, len);
                if (type == 1 && len >= 4) {
                    int w = ((buf[0] & 0xff) << 8) | (buf[1] & 0xff);
                    int h = ((buf[2] & 0xff) << 8) | (buf[3] & 0xff);
                    onVideoSize(w, h);
                } else if (type == 2) {
                    feed(buf, len);
                } else if (type == 4 && len >= 1) {
                    boolean show = buf[0] != 0; // a text field was tapped, or something else
                    runOnUiThread(() -> {
                        if (show) showKeyboard(true);
                        else if (keyboardAuto) hideKeyboard();
                    });
                } else if (type == 3) {
                    String text = new String(buf, 0, len, java.nio.charset.StandardCharsets.UTF_8);
                    String note = SettingsDialog.saveInfo(MainActivity.this, text);
                    runOnUiThread(() -> {
                        showWebMode(text);
                        if (!note.isEmpty()) {
                            if (noteToast != null) noteToast.cancel();
                            noteToast = Toast.makeText(MainActivity.this, note, Toast.LENGTH_SHORT);
                            noteToast.show();
                        } else if (!hintShown) {
                            hintShown = true;
                            Toast.makeText(MainActivity.this,
                                    "Settings: press Back, or double tap with three fingers", Toast.LENGTH_LONG).show();
                        }
                    });
                }
            }
        }

        private byte[] hello() {
            int w, h;
            if (Build.VERSION.SDK_INT >= 30) {
                Rect b = getWindowManager().getCurrentWindowMetrics().getBounds();
                w = b.width();
                h = b.height();
            } else {
                DisplayMetrics m = new DisplayMetrics();
                getWindowManager().getDefaultDisplay().getRealMetrics(m);
                w = m.widthPixels;
                h = m.heightPixels;
            }
            int dpi = getResources().getDisplayMetrics().densityDpi;
            // The settings, and the key that shows the PC we are the app it set up.
            byte[] prefs = (SettingsDialog.prefsText(MainActivity.this)
                    + "key=" + KeyReceiver.key(MainActivity.this) + "\n")
                    .getBytes(java.nio.charset.StandardCharsets.UTF_8);
            byte[] head = {'T', 'D', 'S', 'P', 2,
                    (byte) (w >> 8), (byte) w, (byte) (h >> 8), (byte) h, (byte) (dpi >> 8), (byte) dpi,
                    (byte) (prefs.length >> 8), (byte) prefs.length};
            byte[] all = new byte[head.length + prefs.length];
            System.arraycopy(head, 0, all, 0, head.length);
            System.arraycopy(prefs, 0, all, head.length, prefs.length);
            return all;
        }

        private void onVideoSize(int w, int h) {
            if (w <= 0 || h <= 0) return;
            releaseCodec(); // new size: start a fresh decoder
            runOnUiThread(() -> {
                videoW = w;
                videoH = h;
                layoutVideo();
            });
            pendingW = w;
            pendingH = h;
        }

        private int pendingW, pendingH;

        private void feed(byte[] data, int len) throws IOException {
            if (codec == null) {
                // Wait for a full picture: it carries the SPS and PPS the decoder needs.
                byte[][] csd = findSpsPps(data, len);
                if (csd == null) return;
                startCodec(csd[0], csd[1]);
            }
            try {
                int idx = codec.dequeueInputBuffer(100_000);
                if (idx < 0) return; // decoder busy: drop this frame
                ByteBuffer ib = codec.getInputBuffer(idx);
                ib.clear();
                ib.put(data, 0, len);
                codec.queueInputBuffer(idx, 0, len, System.nanoTime() / 1000, 0);
            } catch (IllegalStateException e) {
                throw new IOException("decoder failed: " + e);
            }
        }

        private void startCodec(byte[] sps, byte[] pps) throws IOException {
            int w = pendingW > 0 ? pendingW : 1920, h = pendingH > 0 ? pendingH : 1080;
            MediaFormat f = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h);
            f.setByteBuffer("csd-0", ByteBuffer.wrap(sps));
            f.setByteBuffer("csd-1", ByteBuffer.wrap(pps));
            f.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, Math.max(w * h, 1 << 20));
            f.setInteger(MediaFormat.KEY_PRIORITY, 0); // real-time
            if (Build.VERSION.SDK_INT >= 30) f.setInteger(MediaFormat.KEY_LOW_LATENCY, 1);
            MediaCodec c = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC);
            try {
                c.configure(f, target, null, 0);
            } catch (Exception e) {
                // Some decoders refuse the low-latency key; try again without it.
                f.removeKey(MediaFormat.KEY_LOW_LATENCY);
                c.configure(f, target, null, 0);
            }
            c.start();
            codec = c;
            Log.i(TAG, "decoder " + c.getName() + " started " + w + "x" + h);
            drain = new Thread(() -> drainLoop(c), "decoder-out");
            drain.start();
        }

        private void drainLoop(MediaCodec c) {
            MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
            boolean first = true;
            try {
                while (!stopped && codec == c) {
                    int idx = c.dequeueOutputBuffer(info, 50_000);
                    if (idx >= 0) {
                        c.releaseOutputBuffer(idx, true); // draw it now
                        if (first) {
                            first = false;
                            showStatus(false);
                        }
                    }
                }
            } catch (IllegalStateException ignored) {
                // codec was released
            }
        }

        private void releaseCodec() {
            MediaCodec c = codec;
            codec = null;
            if (c != null) {
                if (drain != null) {
                    try { drain.join(500); } catch (InterruptedException ignored) { }
                }
                try { c.stop(); } catch (Exception ignored) { }
                try { c.release(); } catch (Exception ignored) { }
            }
        }
    }

    /**
     * Finds the SPS (NAL type 7) and PPS (type 8) in an Annex-B access unit,
     * each returned with a 4-byte start code. Null if either is missing.
     */
    static byte[][] findSpsPps(byte[] d, int len) {
        byte[] sps = null, pps = null;
        int i = 0;
        int start = -1;
        int type = -1;
        while (i + 3 <= len) {
            boolean sc3 = d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1;
            if (sc3) {
                int scStart = (i > 0 && d[i - 1] == 0) ? i - 1 : i;
                if (start >= 0) {
                    byte[] nal = cut(d, start, scStart);
                    if (type == 7) sps = nal;
                    if (type == 8) pps = nal;
                }
                start = i + 3;
                type = start < len ? d[start] & 0x1f : -1;
                i += 3;
            } else {
                i++;
            }
        }
        if (start >= 0 && start < len) {
            byte[] nal = cut(d, start, len);
            if (type == 7) sps = nal;
            if (type == 8) pps = nal;
        }
        return (sps != null && pps != null) ? new byte[][]{sps, pps} : null;
    }

    private static byte[] cut(byte[] d, int from, int to) {
        byte[] r = new byte[4 + (to - from)];
        r[3] = 1;
        System.arraycopy(d, from, r, 4, to - from);
        return r;
    }
}
