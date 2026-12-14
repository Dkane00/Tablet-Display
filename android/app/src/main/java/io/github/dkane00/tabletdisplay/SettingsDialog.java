package io.github.dkane00.tabletdisplay;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.SharedPreferences;
import android.graphics.Typeface;
import android.text.InputType;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ArrayAdapter;
import android.widget.CheckBox;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.List;

/**
 * The tablet's Settings screen. Every choice starts as "PC setting", which
 * means: use what ~/.config/tablet-display/config on the PC says. Other
 * choices are sent to the PC each time the app connects.
 *
 * What the PC has (its monitors, its own settings) is remembered from the last
 * connection in the "info" preferences, so the menu can show real names.
 */
final class SettingsDialog {
    static final String PREFS = "settings";
    static final String INFO = "pc_info";
    /** Which sections of this screen the user has opened or closed. */
    private static final String SCREEN = "settings_screen";
    /** The settings the tablet may choose (same names as the PC's config file). */
    static final String[] KEYS = {"mode", "output", "extend_size", "extend_side", "touch_input", "keyboard", "web_url"};

    interface OnSaved {
        void saved();
    }

    /** One menu: what is shown, and the value sent to the PC ("" = PC setting). */
    private static final class Menu {
        final String key;
        final List<String> labels = new ArrayList<>();
        final List<String> values = new ArrayList<>();
        Spinner spinner;

        Menu(String key, String pcValue) {
            this.key = key;
            add("PC setting" + (pcValue.isEmpty() ? "" : " (" + pcValue + ")"), "");
        }

        Menu add(String label, String value) {
            labels.add(label);
            values.add(value);
            return this;
        }
    }

    static void show(Activity a, OnSaved onSaved, Runnable onExit) {
        SharedPreferences prefs = a.getSharedPreferences(PREFS, Activity.MODE_PRIVATE);
        SharedPreferences info = a.getSharedPreferences(INFO, Activity.MODE_PRIVATE);
        if ("web".equals(info.getString("mode", ""))) {
            showWeb(a, prefs, info, onSaved, onExit);
            return;
        }
        boolean extendOk = !"0".equals(info.getString("extend_available", "1"));

        List<Menu> menus = new ArrayList<>();

        Menu mode = new Menu("mode", info.getString("pc.mode", ""))
                .add("Mirror — show a copy of one PC monitor", "mirror")
                .add(extendOk ? "Extend — the tablet is an extra monitor"
                        : "Extend — not installed on the PC (setup/install-evdi.sh)", "extend");
        menus.add(mode);

        menus.add(new Menu("touch_input", info.getString("pc.touch_input", ""))
                .add("Mouse — tap = click, hold = right click, two fingers = scroll", "mouse")
                .add("Touch — a real touch screen, for touch-aware apps", "touch"));

        menus.add(new Menu("keyboard", info.getString("pc.keyboard", ""))
                .add("Automatic — opens when you tap a text field", "auto")
                .add("Manual — only with a three-finger swipe up", "manual"));

        Menu output = new Menu("output", info.getString("pc.output", ""))
                .add("Main (primary) monitor", "primary");
        String monitors = info.getString("monitors", "");
        if (!monitors.isEmpty()) {
            for (String m : monitors.split(",")) {
                String name = m.trim().split(" ")[0];
                if (!name.isEmpty()) output.add(m.trim(), name);
            }
        }
        menus.add(output);

        menus.add(new Menu("extend_size", info.getString("pc.extend_size", ""))
                .add("Auto — 80% of the tablet (1600×960 here), easier to read", "auto")
                .add("Native — every tablet pixel (2000×1200), smallest text", "native")
                .add("1280×768 — big text, lighter on the PC", "1280x768")
                .add("1000×600 — biggest text, lightest", "1000x600"));

        menus.add(new Menu("extend_side", info.getString("pc.extend_side", ""))
                .add("Right of the other monitors", "right")
                .add("Left of the other monitors", "left")
                .add("Above", "above")
                .add("Below", "below"));

        // The section for the mode in use starts open, until the user says otherwise.
        String using = info.getString("mode", "mirror");
        SharedPreferences screen = a.getSharedPreferences(SCREEN, Activity.MODE_PRIVATE);
        String[] titles = {"Mode", "Touch style (both modes)",
                "Keyboard (three fingers: swipe up to open, down to close)", "Monitor to mirror",
                "Size of the extra monitor", "Where the extra monitor goes"};

        float dp = a.getResources().getDisplayMetrics().density;
        LinearLayout list = new LinearLayout(a);
        list.setOrientation(LinearLayout.VERTICAL);
        int pad = (int) (20 * dp);
        list.setPadding(pad, (int) (8 * dp), pad, 0);

        // What the PC is doing right now goes first.
        String note = info.getString("in_use", "");
        if (!note.isEmpty()) {
            TextView t = new TextView(a);
            t.setText(note);
            t.setTextSize(14);
            t.setPadding(0, 0, 0, 0);
            list.addView(t);
        }
        LinearLayout into = list; // where the next menu goes: the screen or a section
        for (int i = 0; i < menus.size(); i++) {
            Menu m = menus.get(i);
            if (m.key.equals("output")) {
                into = addSection(a, list, screen, "Mirror mode", "open_mirror", using.equals("mirror"));
                addTip(a, into, "Swipe left or right with three fingers to show the next monitor.");
            } else if (m.key.equals("extend_size")) {
                into = addSection(a, list, screen, "Extend mode", "open_extend", using.equals("extend"));
            }
            TextView t = new TextView(a);
            t.setText(titles[i]);
            t.setTypeface(Typeface.DEFAULT_BOLD);
            t.setTextSize(16);
            t.setPadding(0, (int) (14 * dp), 0, (int) (2 * dp));
            into.addView(t);

            Spinner sp = new Spinner(a, Spinner.MODE_DROPDOWN);
            ArrayAdapter<String> ad = new ArrayAdapter<>(a, android.R.layout.simple_spinner_item, m.labels);
            ad.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
            sp.setAdapter(ad);
            int at = m.values.indexOf(prefs.getString(m.key, ""));
            if (at < 0) {
                // A saved monitor the PC no longer has: keep it, so it is not lost silently.
                String saved = prefs.getString(m.key, "");
                m.add(saved + " (not seen on the PC last time)", saved);
                ad.notifyDataSetChanged();
                at = m.values.size() - 1;
            }
            sp.setSelection(at);
            m.spinner = sp;
            into.addView(sp, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        addDivider(a, list);
        TextView hint = new TextView(a);
        hint.setText("Open this screen with Back or a three-finger double tap. Saving reconnects in a moment.");
        hint.setTextSize(13);
        hint.setAlpha(0.7f);
        hint.setPadding(0, (int) (16 * dp), 0, (int) (8 * dp));
        list.addView(hint);

        ScrollView scroll = new ScrollView(a);
        scroll.addView(list);

        new AlertDialog.Builder(a)
                .setTitle("Tablet Display settings")
                .setView(scroll)
                .setPositiveButton("Save", (d, w) -> {
                    SharedPreferences.Editor e = prefs.edit();
                    for (Menu m : menus) {
                        int pos = m.spinner.getSelectedItemPosition();
                        e.putString(m.key, pos >= 0 && pos < m.values.size() ? m.values.get(pos) : "");
                    }
                    e.apply();
                    onSaved.saved();
                })
                .setNegativeButton("Cancel", null)
                .setNeutralButton("Close app", (d, w) -> onExit.run())
                .show();
    }

    /** Settings when the PC is showing a web page: the address and the bar. */
    private static void showWeb(Activity a, SharedPreferences prefs, SharedPreferences info,
            OnSaved onSaved, Runnable onExit) {
        float dp = a.getResources().getDisplayMetrics().density;
        LinearLayout list = new LinearLayout(a);
        list.setOrientation(LinearLayout.VERTICAL);
        int pad = (int) (20 * dp);
        list.setPadding(pad, (int) (8 * dp), pad, 0);

        TextView title = new TextView(a);
        title.setText("Web address");
        title.setTypeface(Typeface.DEFAULT_BOLD);
        title.setTextSize(16);
        list.addView(title);

        String pcUrl = info.getString("pc.web_url", "");
        EditText url = new EditText(a);
        url.setSingleLine(true);
        url.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        url.setHint("PC setting: " + pcUrl);
        url.setText(prefs.getString("web_url", ""));
        list.addView(url);
        addTip(a, list, "localhost means the computer on the other end of the USB cable. "
                + "Leave this empty to use that computer's setting.");

        CheckBox bar = new CheckBox(a);
        bar.setText("Show the address bar");
        bar.setChecked(showAddressBar(a));
        list.addView(bar);
        addTip(a, list, "Without the bar: three fingers double tap for this screen, "
                + "swipe right to go back.");

        ScrollView scroll = new ScrollView(a);
        scroll.addView(list);
        new AlertDialog.Builder(a)
                .setTitle("Tablet Display settings")
                .setView(scroll)
                .setPositiveButton("Save", (d, w) -> {
                    prefs.edit()
                            .putString("web_url", url.getText().toString().replaceAll("\\s", ""))
                            .putBoolean("web_bar", bar.isChecked())
                            .apply();
                    onSaved.saved();
                })
                .setNegativeButton("Cancel", null)
                .setNeutralButton("Close app", (d, w) -> onExit.run())
                .show();
    }

    static boolean showAddressBar(Activity a) {
        return a.getSharedPreferences(PREFS, Activity.MODE_PRIVATE).getBoolean("web_bar", true);
    }

    /**
     * A line, a heading that opens and closes the section when tapped, and the
     * section itself (returned). A tap is remembered under "key", even if the
     * screen is then cancelled.
     */
    private static LinearLayout addSection(Activity a, LinearLayout list, SharedPreferences screen,
            String name, String key, boolean openByDefault) {
        addDivider(a, list);
        float dp = a.getResources().getDisplayMetrics().density;
        TextView heading = new TextView(a);
        heading.setTypeface(Typeface.DEFAULT_BOLD);
        heading.setTextSize(20);
        heading.setPadding(0, (int) (12 * dp), 0, (int) (8 * dp));
        heading.setMinHeight((int) (48 * dp)); // easy to hit with a finger
        list.addView(heading, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout body = new LinearLayout(a);
        body.setOrientation(LinearLayout.VERTICAL);
        list.addView(body);

        boolean open = screen.getBoolean(key, openByDefault);
        showSection(heading, body, name, open);
        heading.setOnClickListener(v -> {
            boolean nowOpen = body.getVisibility() != View.VISIBLE;
            showSection(heading, body, name, nowOpen);
            screen.edit().putBoolean(key, nowOpen).apply();
        });
        return body;
    }

    private static void showSection(TextView heading, View body, String name, boolean open) {
        heading.setText((open ? "▼  " : "▶  ") + name);
        body.setVisibility(open ? View.VISIBLE : View.GONE);
    }

    private static void addTip(Activity a, LinearLayout list, String text) {
        TextView tip = new TextView(a);
        tip.setText(text);
        tip.setTextSize(13);
        tip.setAlpha(0.7f);
        list.addView(tip);
    }

    private static void addDivider(Activity a, LinearLayout list) {
        float dp = a.getResources().getDisplayMetrics().density;
        View line = new View(a);
        line.setBackgroundColor(0x66888888);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, Math.max(1, (int) dp));
        lp.topMargin = (int) (16 * dp);
        list.addView(line, lp);
    }

    /** The tablet's choices as "key=value" lines for the PC (empty = PC setting). */
    static String prefsText(Activity a) {
        SharedPreferences prefs = a.getSharedPreferences(PREFS, Activity.MODE_PRIVATE);
        StringBuilder sb = new StringBuilder();
        for (String k : KEYS) sb.append(k).append('=').append(prefs.getString(k, "")).append('\n');
        return sb.toString();
    }

    /** Remembers what the PC told us (monitors, settings in use). Returns its note, if any. */
    static String saveInfo(Activity a, String text) {
        SharedPreferences.Editor e = a.getSharedPreferences(INFO, Activity.MODE_PRIVATE).edit();
        String note = "";
        StringBuilder inUse = new StringBuilder("Now: ");
        for (String line : text.split("\n")) {
            int eq = line.indexOf('=');
            if (eq <= 0) continue;
            String k = line.substring(0, eq).trim(), v = line.substring(eq + 1).trim();
            e.putString(k, v);
            if (k.equals("note")) note = v;
            if (k.equals("mode")) inUse.append(v);
            if (k.equals("output") && text.contains("\nmode=mirror")) inUse.append(" of ").append(v);
        }
        e.putString("in_use", inUse.toString());
        e.apply();
        // The monitor was changed by swiping: remember it like a menu choice.
        String swipedTo = "";
        for (String line : text.split("\n")) {
            if (line.startsWith("switched=")) swipedTo = line.substring("switched=".length()).trim();
        }
        if (!swipedTo.isEmpty()) {
            a.getSharedPreferences(PREFS, Activity.MODE_PRIVATE).edit().putString("output", swipedTo).apply();
        }
        return note;
    }

    private SettingsDialog() { }
}
