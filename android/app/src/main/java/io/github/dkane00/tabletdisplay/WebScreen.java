package io.github.dkane00.tabletdisplay;

import android.app.Activity;
import android.app.AlertDialog;
import android.graphics.Color;
import android.net.Uri;
import android.net.http.SslError;
import android.text.InputType;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.webkit.HttpAuthHandler;
import android.webkit.SslErrorHandler;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

/**
 * "Web page" mode: the page the PC names, full screen, under a thin bar with
 * back, reload, the address and Settings. Touch and the on-screen keyboard are
 * the tablet's own. Three fingers: double tap = Settings, swipe right = back,
 * swipe left = forward.
 */
final class WebScreen extends LinearLayout {
    private final Activity activity;
    private final Runnable openSettings;
    private final LinearLayout bar;
    private final TextView addressView;
    private final WebView web;
    private final ThreeFingerGesture threeFingers;

    /** The address as the user knows it, and the one actually loaded for it. */
    private String address = "";
    private String load = "";

    WebScreen(Activity activity, Runnable openSettings) {
        super(activity);
        this.activity = activity;
        this.openSettings = openSettings;
        setOrientation(VERTICAL);
        setBackgroundColor(Color.BLACK);
        float dp = getResources().getDisplayMetrics().density;
        threeFingers = new ThreeFingerGesture(30 * dp, 80 * dp);

        bar = new LinearLayout(activity);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        addButton("‹", v -> back());
        web = new WebView(activity);
        addButton("↻", v -> web.reload());
        addressView = new TextView(activity);
        addressView.setTextColor(0xFFCCCCCC);
        addressView.setTextSize(15);
        addressView.setSingleLine(true);
        addressView.setEllipsize(TextUtils.TruncateAt.END);
        addressView.setGravity(Gravity.CENTER_VERTICAL);
        addressView.setPadding((int) (12 * dp), 0, (int) (12 * dp), 0);
        addressView.setOnClickListener(v -> openSettings.run()); // change it there
        bar.addView(addressView, new LayoutParams(0, LayoutParams.MATCH_PARENT, 1));
        addButton("⚙", v -> openSettings.run());
        addView(bar, new LayoutParams(LayoutParams.MATCH_PARENT, (int) (44 * dp)));

        setUpPage();
        addView(web, new LayoutParams(LayoutParams.MATCH_PARENT, 0, 1));
        setVisibility(GONE);
    }

    private void addButton(String label, OnClickListener click) {
        float dp = getResources().getDisplayMetrics().density;
        Button b = new Button(activity, null, android.R.attr.borderlessButtonStyle);
        b.setText(label);
        b.setTextSize(20);
        b.setTextColor(Color.WHITE);
        b.setPadding(0, 0, 0, 0);
        b.setOnClickListener(click);
        bar.addView(b, new LayoutParams((int) (56 * dp), LayoutParams.MATCH_PARENT));
    }

    @SuppressWarnings("SetJavaScriptEnabled")
    private void setUpPage() {
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setUseWideViewPort(true);
        s.setLoadWithOverviewMode(true);
        s.setBuiltInZoomControls(true); // pinch to zoom
        s.setDisplayZoomControls(false);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                String scheme = request.getUrl().getScheme();
                // Web links stay here; anything else (mailto:, intent:) is ignored.
                return !"http".equals(scheme) && !"https".equals(scheme);
            }

            @Override
            public void doUpdateVisitedHistory(WebView view, String url, boolean reload) {
                addressView.setText(shown(url));
            }

            @Override
            public void onReceivedHttpAuthRequest(WebView view, HttpAuthHandler handler,
                    String host, String realm) {
                askPassword(handler, realm);
            }

            @Override
            public void onReceivedError(WebView view, WebResourceRequest request,
                    WebResourceError error) {
                if (request.isForMainFrame()) {
                    say("Can't open " + shown(request.getUrl().toString()) + ": " + error.getDescription());
                }
            }

            @Override
            public void onReceivedSslError(WebView view, SslErrorHandler handler, SslError error) {
                handler.cancel();
                say("The page's security certificate is not trusted. Try http:// instead of https://.");
            }
        });
        web.setOnTouchListener((v, ev) -> threeFingerTouch(ev));
    }

    /** Takes three finger gestures for the app; everything else is the page's. */
    private boolean threeFingerTouch(MotionEvent ev) {
        int action = ev.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) threeFingers.start(ev.getEventTime());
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
        if (!threeFingers.active()) {
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) threeFingers.cancel();
            return false;
        }
        if (!wasThree) { // tell the page to forget the fingers it has seen
            MotionEvent cancel = MotionEvent.obtain(ev);
            cancel.setAction(MotionEvent.ACTION_CANCEL);
            web.onTouchEvent(cancel);
            cancel.recycle();
        }
        if (action == MotionEvent.ACTION_UP) onGesture(threeFingers.end(ev.getEventTime()));
        if (action == MotionEvent.ACTION_CANCEL) threeFingers.cancel();
        return true;
    }

    private void onGesture(ThreeFingerGesture.Result result) {
        switch (result) {
            case DOUBLE_TAP:
                openSettings.run();
                break;
            case SWIPE_RIGHT:
                back();
                break;
            case SWIPE_LEFT:
                if (web.canGoForward()) web.goForward();
                break;
            default:
                break;
        }
    }

    /** The PC says what to show. The same page again (a reconnect) is left as it is. */
    void show(String newLoad, String newAddress, boolean showBar) {
        bar.setVisibility(showBar ? VISIBLE : GONE);
        setVisibility(VISIBLE);
        if (newLoad.equals(load) && newAddress.equals(address)) return;
        load = newLoad;
        address = newAddress;
        addressView.setText(address);
        web.clearHistory();
        web.loadUrl(load);
    }

    /** Leave web mode (the PC is showing its screen instead). */
    void hide() {
        if (getVisibility() != VISIBLE) return;
        setVisibility(GONE);
        load = address = "";
        web.loadUrl("about:blank");
    }

    boolean showing() {
        return getVisibility() == VISIBLE;
    }

    /** True if there was a page to go back to. */
    boolean back() {
        if (!web.canGoBack()) return false;
        web.goBack();
        return true;
    }

    void pause() {
        web.onPause();
    }

    void resume() {
        web.onResume();
    }

    void destroy() {
        removeView(web);
        web.destroy();
    }

    /** A loaded address written the way the user typed it (not 127.0.0.1:27080). */
    private String shown(String url) {
        Uri from = Uri.parse(load), to = Uri.parse(address), now = Uri.parse(url);
        if (from.getAuthority() == null || !from.getAuthority().equals(now.getAuthority())) return url;
        return now.buildUpon().encodedAuthority(to.getEncodedAuthority()).build().toString();
    }

    private void askPassword(HttpAuthHandler handler, String realm) {
        LinearLayout box = new LinearLayout(activity);
        box.setOrientation(VERTICAL);
        int pad = (int) (20 * getResources().getDisplayMetrics().density);
        box.setPadding(pad, 0, pad, 0);
        EditText user = new EditText(activity);
        user.setHint("User name");
        user.setSingleLine(true);
        user.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        EditText password = new EditText(activity);
        password.setHint("Password");
        password.setSingleLine(true);
        password.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        box.addView(user);
        box.addView(password);
        new AlertDialog.Builder(activity)
                .setTitle("Sign in" + (realm.isEmpty() ? "" : " to " + realm))
                .setView(box)
                .setPositiveButton("Sign in", (d, w) ->
                        handler.proceed(user.getText().toString(), password.getText().toString()))
                .setNegativeButton("Cancel", (d, w) -> handler.cancel())
                .setOnCancelListener(d -> handler.cancel())
                .show();
    }

    private void say(String text) {
        Toast.makeText(activity, text, Toast.LENGTH_LONG).show();
    }
}
