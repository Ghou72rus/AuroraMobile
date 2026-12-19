package com.aurora.browser;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ValueAnimator;
import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.util.Base64;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.animation.DecelerateInterpolator;
import android.webkit.CookieManager;
import android.webkit.JavascriptInterface;
import android.webkit.WebChromeClient;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.Toast;

import java.io.ByteArrayOutputStream;
import java.util.HashMap;
import java.util.Map;

/**
 * Thin native shell of the Aurora browser.
 *
 * Layout: a FrameLayout holding one WebView per tab (stacked, only the active
 * one is VISIBLE) plus an overlay WebView on top that renders the whole
 * browser chrome (address bar, tab switcher, settings…) as HTML/CSS.
 *
 * Every decision (tabs, history, themes, incognito, URLs) lives in Rust;
 * this class only creates views and forwards events.
 */
public class MainActivity extends Activity {

    static final String DESKTOP_UA =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
            + "(KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

    private FrameLayout root;
    private FrameLayout contentHost;
    private WebView chrome;
    private View progress;

    private final Map<Integer, WebView> tabViews = new HashMap<Integer, WebView>();
    private int nextTabId = 1;
    private int activeTab = -1;
    private int chromeMode = 1;
    private int barPx = 0;
    private int statusPx = 0;
    private boolean desktopMode = false;
    private ValueAnimator chromeAnim;
    private Bridge bridge;

    // ------------------------------------------------------------------
    // JS bridge: window.Aurora.post(json) -> Rust.onMessage (main thread)
    // ------------------------------------------------------------------
    public class Bridge {
        @JavascriptInterface
        public void post(final String message) {
            if (message == null) return;
            runOnUiThread(new Runnable() {
                public void run() {
                    Rust.onMessage(message);
                }
            });
        }
    }

    // ------------------------------------------------------------------
    // lifecycle
    // ------------------------------------------------------------------
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        bridge = new Bridge();

        statusPx = statusBarHeight();
        barPx = dp(64); // window content starts below the status bar

        root = new FrameLayout(this);
        root.setBackgroundColor(Color.parseColor("#0B1020"));

        contentHost = new FrameLayout(this);
        root.addView(contentHost, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));

        // thin native progress line (visible only while the chrome bar is hidden)
        progress = new View(this);
        GradientDrawable gd = new GradientDrawable(
                GradientDrawable.Orientation.LEFT_RIGHT,
                new int[]{0xFF22D3EE, 0xFF7C5CFF, 0xFFFF4D9A});
        progress.setBackground(gd);
        progress.setAlpha(0f);
        progress.setPivotX(0f);
        FrameLayout.LayoutParams plc = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, dp(3));
        plc.gravity = Gravity.TOP;
        root.addView(progress, plc);

        // chrome overlay webview
        chrome = new WebView(this);
        configureSettings(chrome.getSettings(), true);
        chrome.setBackgroundColor(Color.TRANSPARENT);
        chrome.setVerticalScrollBarEnabled(false);
        chrome.setWebChromeClient(new WebChromeClient());
        // the chrome UI page needs the bridge from the very first script line
        chrome.addJavascriptInterface(bridge, "Aurora");
        FrameLayout.LayoutParams clp = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, barPx, Gravity.TOP);
        root.addView(chrome, clp);

        setContentView(root);

        chrome.loadUrl("file:///android_asset/index.html?sb=0");
        Rust.init(this, getFilesDir().getAbsolutePath());
        Rust.lifecycle("create");
    }

    @Override
    protected void onResume() {
        super.onResume();
        Rust.lifecycle("resume");
        for (WebView v : tabViews.values()) {
            try { v.onResume(); } catch (Exception ignored) {}
        }
    }

    @Override
    protected void onPause() {
        for (WebView v : tabViews.values()) {
            try { v.onPause(); } catch (Exception ignored) {}
        }
        Rust.lifecycle("pause");
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        Rust.lifecycle("destroy");
        for (WebView v : tabViews.values()) {
            try { v.destroy(); } catch (Exception ignored) {}
        }
        tabViews.clear();
        super.onDestroy();
    }

    @Override
    public void onBackPressed() {
        int r = Rust.backRequested();
        if (r != 0) {
            super.onBackPressed();
        }
    }

    // ------------------------------------------------------------------
    // webview plumbing
    // ------------------------------------------------------------------
    private void configureSettings(WebSettings s, boolean isChrome) {
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setDatabaseEnabled(true);
        s.setAllowFileAccess(true);
        s.setAllowContentAccess(true);
        s.setMediaPlaybackRequiresUserGesture(true);
        s.setLoadWithOverviewMode(true);
        s.setUseWideViewPort(true);
        s.setSupportZoom(!isChrome);
        s.setBuiltInZoomControls(!isChrome);
        s.setDisplayZoomControls(false);
        s.setCacheMode(WebSettings.LOAD_DEFAULT);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE);
        s.setJavaScriptCanOpenWindowsAutomatically(false);
        s.setSupportMultipleWindows(false);
        if (desktopMode && !isChrome) {
            s.setUserAgentString(DESKTOP_UA);
        }
    }

    private WebView createTabView(int id, String url) {
        WebView v = new WebView(this);
        configureSettings(v.getSettings(), false);
        v.setBackgroundColor(Color.WHITE);
        v.setWebViewClient(new TabClient(id));
        v.setWebChromeClient(new TabChrome(id));
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT);
        contentHost.addView(v, lp);
        v.setVisibility(View.INVISIBLE); // Rust will select the active one
        applyBridge(v, url);
        v.loadUrl(url);
        return v;
    }

    private void applyBridge(WebView v, String url) {
        if (url != null && url.startsWith("file:///android_asset/newtab")) {
            v.addJavascriptInterface(bridge, "Aurora");
        } else {
            v.removeJavascriptInterface("Aurora");
        }
    }

    private WebView activeView() {
        if (activeTab < 0) return null;
        return tabViews.get(Integer.valueOf(activeTab));
    }

    private String schemeOf(String url) {
        int i = url.indexOf(':');
        if (i <= 0 || i > 16) return "";
        return url.substring(0, i);
    }

    // ------------------------------------------------------------------
    // WebView clients
    // ------------------------------------------------------------------
    private class TabClient extends WebViewClient {
        final int id;

        TabClient(int id) {
            this.id = id;
        }

        @Override
        public boolean shouldOverrideUrlLoading(WebView view, String url) {
            String scheme = schemeOf(url);
            if (scheme.equals("http") || scheme.equals("https") || scheme.equals("about")
                    || scheme.equals("data") || scheme.equals("blob") || scheme.equals("javascript")) {
                return false;
            }
            if (url.startsWith("file:///android_asset/")) {
                return false;
            }
            send("{\"t\":\"ext\",\"u\":" + jsonString(url) + "}");
            return true;
        }

        @Override
        public void onPageStarted(WebView view, String url, Bitmap favicon) {
            applyBridge(view, url);
            send("{\"t\":\"page\",\"e\":\"started\",\"tab\":" + id
                    + ",\"u\":" + jsonString(url) + "}");
        }

        @Override
        public void onPageFinished(WebView view, String url) {
            String title = view.getTitle();
            if (title == null) title = "";
            send("{\"t\":\"page\",\"e\":\"finished\",\"tab\":" + id
                    + ",\"u\":" + jsonString(url)
                    + ",\"v\":" + jsonString(title)
                    + ",\"can\":" + (view.canGoBack() ? "true" : "false") + "}");
            send("{\"t\":\"page\",\"e\":\"backstate\",\"tab\":" + id
                    + ",\"can\":" + (view.canGoBack() ? "true" : "false") + "}");
        }
    }

    private class TabChrome extends WebChromeClient {
        final int id;

        TabChrome(int id) {
            this.id = id;
        }

        @Override
        public void onReceivedTitle(WebView view, String title) {
            if (title == null) title = "";
            send("{\"t\":\"page\",\"e\":\"title\",\"tab\":" + id
                    + ",\"v\":" + jsonString(title) + "}");
        }

        @Override
        public void onProgressChanged(WebView view, int newProgress) {
            send("{\"t\":\"page\",\"e\":\"progress\",\"tab\":" + id
                    + ",\"p\":" + newProgress + "}");
            if (id == activeTab) {
                if (chromeMode == 0) {
                    if (newProgress < 100) {
                        progress.setAlpha(1f);
                        progress.setScaleX(Math.max(0.02f, newProgress / 100f));
                    } else {
                        progress.animate().alpha(0f).setDuration(280).start();
                    }
                } else {
                    progress.setAlpha(0f);
                }
            }
        }
    }

    private void send(String json) {
        try {
            Rust.onMessage(json);
        } catch (Throwable ignored) {
        }
    }

    // ------------------------------------------------------------------
    // Rust -> Java dispatcher. Called on the main thread, never re-entrant
    // into Rust while the state lock is held.
    // ------------------------------------------------------------------
    public String call(String method, String arg) {
        try {
            if (method.equals("newTab")) {
                int sep = arg.indexOf('|');
                int id = Integer.parseInt(arg.substring(0, sep));
                String url = arg.substring(sep + 1);
                if (id <= 0) id = nextTabId++;
                if (id >= nextTabId) nextTabId = id + 1;
                WebView v = createTabView(id, url);
                tabViews.put(Integer.valueOf(id), v);
                return String.valueOf(id);
            }
            if (method.equals("open")) {
                int sep = arg.indexOf('|');
                int id = Integer.parseInt(arg.substring(0, sep));
                String url = arg.substring(sep + 1);
                WebView v = tabViews.get(Integer.valueOf(id));
                if (v != null) {
                    applyBridge(v, url);
                    v.loadUrl(url);
                }
                return "ok";
            }
            if (method.equals("back")) {
                WebView v = tabViews.get(Integer.valueOf(Integer.parseInt(arg)));
                if (v != null && v.canGoBack()) v.goBack();
                return "ok";
            }
            if (method.equals("forward")) {
                WebView v = tabViews.get(Integer.valueOf(Integer.parseInt(arg)));
                if (v != null && v.canGoForward()) v.goForward();
                return "ok";
            }
            if (method.equals("reload")) {
                WebView v = tabViews.get(Integer.valueOf(Integer.parseInt(arg)));
                if (v != null) v.reload();
                return "ok";
            }
            if (method.equals("stop")) {
                WebView v = tabViews.get(Integer.valueOf(Integer.parseInt(arg)));
                if (v != null) v.stopLoading();
                return "ok";
            }
            if (method.equals("select")) {
                selectTab(Integer.parseInt(arg));
                return "ok";
            }
            if (method.equals("close")) {
                closeTab(Integer.parseInt(arg));
                return "ok";
            }
            if (method.equals("chrome")) {
                setChromeMode(Integer.parseInt(arg));
                return "ok";
            }
            if (method.equals("eval")) {
                int target = arg.charAt(0) - '0';
                String js = arg.substring(2);
                if (target == 0) {
                    if (chrome != null) chrome.evaluateJavascript(js, null);
                    // keep the start page in sync with the chrome UI state
                    WebView av = activeView();
                    if (av != null && av.getUrl() != null
                            && av.getUrl().startsWith("file:///android_asset/newtab")) {
                        av.evaluateJavascript(js, null);
                    }
                } else {
                    WebView t = activeView();
                    if (t != null) t.evaluateJavascript(js, null);
                }
                return "ok";
            }
            if (method.equals("capture")) {
                return capture(Integer.parseInt(arg));
            }
            if (method.equals("intent")) {
                openExternal(arg);
                return "ok";
            }
            if (method.equals("toast")) {
                Toast.makeText(this, arg, Toast.LENGTH_SHORT).show();
                return "ok";
            }
            if (method.equals("ua")) {
                desktopMode = arg.equals("desktop");
                String ua = desktopMode ? DESKTOP_UA
                        : WebSettings.getDefaultUserAgent(getApplicationContext());
                for (WebView v : tabViews.values()) {
                    v.getSettings().setUserAgentString(ua);
                }
                return "ok";
            }
            if (method.equals("incognito")) {
                CookieManager cm = CookieManager.getInstance();
                if (arg.equals("1")) {
                    cm.setAcceptCookie(false);
                } else {
                    cm.setAcceptCookie(true);
                    cm.removeAllCookies(null);
                }
                return "ok";
            }
            if (method.equals("clearData")) {
                CookieManager cm = CookieManager.getInstance();
                cm.setAcceptCookie(true);
                cm.removeAllCookies(null);
                for (WebView v : tabViews.values()) {
                    try {
                        v.clearCache(true);
                        v.clearHistory();
                        v.clearFormData();
                    } catch (Exception ignored) {}
                }
                return "ok";
            }
            if (method.equals("statusbar")) {
                try {
                    int c = Color.parseColor(arg);
                    getWindow().setStatusBarColor(c);
                    if (android.os.Build.VERSION.SDK_INT >= 23) {
                        View d = getWindow().getDecorView();
                        int sys = d.getSystemUiVisibility();
                        double lum = (0.299 * Color.red(c)
                                + 0.587 * Color.green(c)
                                + 0.114 * Color.blue(c)) / 255.0;
                        if (lum > 0.6) {
                            sys |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                        } else {
                            sys &= ~View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                        }
                        d.setSystemUiVisibility(sys);
                    }
                } catch (Throwable ignored) {}
                return "ok";
            }
            if (method.equals("finish")) {
                finishAffinity();
                return "ok";
            }
        } catch (Throwable t) {
            return "";
        }
        return "";
    }

    private void selectTab(int id) {
        WebView next = tabViews.get(Integer.valueOf(id));
        if (next == null) return;
        activeTab = id;
        for (Map.Entry<Integer, WebView> e : tabViews.entrySet()) {
            WebView v = e.getValue();
            if (e.getKey().intValue() == id) {
                v.setVisibility(View.VISIBLE);
                v.bringToFront();
            } else {
                v.setVisibility(View.INVISIBLE);
            }
        }
        // progress line follows the freshly selected tab
        progress.setAlpha(0f);
    }

    private void closeTab(int id) {
        WebView v = tabViews.remove(Integer.valueOf(id));
        if (v == null) return;
        contentHost.removeView(v);
        try { v.destroy(); } catch (Throwable ignored) {}
        if (activeTab == id) {
            activeTab = -1;
        }
    }

    private void openExternal(String url) {
        try {
            android.content.Intent i = android.content.Intent.parseUri(url,
                    android.content.Intent.URI_INTENT_SCHEME);
            if (i.resolveActivity(getPackageManager()) != null) {
                startActivity(i);
            } else {
                Toast.makeText(this, "No app can open " + url, Toast.LENGTH_SHORT).show();
            }
        } catch (Throwable t) {
            Toast.makeText(this, "Can't open " + url, Toast.LENGTH_SHORT).show();
        }
    }

    // ------------------------------------------------------------------
    // chrome overlay mode: 0 hidden, 1 bar, 2 fullscreen
    // ------------------------------------------------------------------
    private void setChromeMode(final int mode) {
        final FrameLayout.LayoutParams lp =
                (FrameLayout.LayoutParams) chrome.getLayoutParams();
        int from = lp.height;
        int target;
        if (mode == 0) {
            target = 0;
        } else if (mode == 1) {
            target = barPx;
        } else {
            int h = root.getHeight();
            target = h > 0 ? h : root.getLayoutParams().height;
            if (target <= 0) target = barPx;
        }
        if (mode == chromeMode && from == target) {
            applyChromeMode(mode);
            return;
        }
        chromeMode = mode;
        if (chromeAnim != null) {
            chromeAnim.cancel();
        }
        if (from == target) {
            applyChromeMode(mode);
            return;
        }
        chromeAnim = ValueAnimator.ofInt(from, target);
        chromeAnim.setDuration(240);
        chromeAnim.setInterpolator(new DecelerateInterpolator(1.5f));
        chromeAnim.addUpdateListener(new ValueAnimator.AnimatorUpdateListener() {
            public void onAnimationUpdate(ValueAnimator a) {
                lp.height = (Integer) a.getAnimatedValue();
                chrome.setLayoutParams(lp);
                syncProgressTop(lp.height);
            }
        });
        chromeAnim.addListener(new AnimatorListenerAdapter() {
            public void onAnimationEnd(Animator a) {
                applyChromeMode(mode);
            }
        });
        chromeAnim.start();
    }

    private void applyChromeMode(int mode) {
        FrameLayout.LayoutParams lp =
                (FrameLayout.LayoutParams) chrome.getLayoutParams();
        lp.gravity = Gravity.TOP;
        if (mode == 0) {
            lp.height = 0;
            chrome.setVisibility(View.GONE);
            progress.setAlpha(0f);
        } else if (mode == 1) {
            lp.height = barPx;
            chrome.setVisibility(View.VISIBLE);
        } else {
            lp.height = FrameLayout.LayoutParams.MATCH_PARENT;
            chrome.setVisibility(View.VISIBLE);
        }
        chrome.setLayoutParams(lp);
        syncProgressTop(lp.height);
    }

    private void syncProgressTop(int chromeHeight) {
        FrameLayout.LayoutParams plc =
                (FrameLayout.LayoutParams) progress.getLayoutParams();
        if (chromeMode == 2) {
            plc.topMargin = 0;
            progress.setAlpha(0f);
        } else {
            plc.topMargin = Math.max(0, chromeHeight - dp(3));
        }
        progress.setLayoutParams(plc);
    }

    // ------------------------------------------------------------------
    // tab screenshots for the switcher
    // ------------------------------------------------------------------
    private String capture(int id) {
        WebView v = tabViews.get(Integer.valueOf(id));
        if (v == null) return "";
        int w = v.getWidth();
        int h = v.getHeight();
        if (w <= 0 || h <= 0) return "";
        try {
            float scale = 0.4f;
            int bw = Math.max(1, Math.round(w * scale));
            int bh = Math.max(1, Math.round(h * scale));
            Bitmap b = Bitmap.createBitmap(bw, bh, Bitmap.Config.ARGB_8888);
            Canvas c = new Canvas(b);
            c.scale((float) bw / (float) w, (float) bh / (float) h);
            v.draw(c);
            ByteArrayOutputStream os = new ByteArrayOutputStream();
            b.compress(Bitmap.CompressFormat.JPEG, 55, os);
            b.recycle();
            return Base64.encodeToString(os.toByteArray(), Base64.NO_WRAP);
        } catch (Throwable t) {
            return "";
        }
    }

    // ------------------------------------------------------------------
    // helpers
    // ------------------------------------------------------------------
    private int dp(float v) {
        return Math.round(TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, v, getResources().getDisplayMetrics()));
    }

    private int statusBarHeight() {
        int id = getResources().getIdentifier("status_bar_height", "dimen", "android");
        if (id > 0) {
            try {
                return getResources().getDimensionPixelSize(id);
            } catch (Throwable ignored) {
            }
        }
        return dp(24);
    }

    private static String jsonString(String s) {
        StringBuilder b = new StringBuilder(s.length() + 8);
        b.append('"');
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"':  b.append("\\\""); break;
                case '\\': b.append("\\\\"); break;
                case '\n': b.append("\\n"); break;
                case '\r': b.append("\\r"); break;
                case '\t': b.append("\\t"); break;
                default:
                    if (c < 0x20) {
                        b.append(String.format("\\u%04x", (int) c));
                    } else {
                        b.append(c);
                    }
            }
        }
        b.append('"');
        return b.toString();
    }
}
