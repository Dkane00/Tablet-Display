package io.github.dkane00.tabletdisplay;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.SharedPreferences;
import android.graphics.Typeface;
import android.view.ViewGroup;
import android.widget.ArrayAdapter;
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
    /** The settings the tablet may choose (same names as the PC's config file). */
    static final String[] KEYS = {"mode", "output", "extend_size", "extend_side", "touch_input"};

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
        boolean extendOk = !"0".equals(info.getString("extend_available", "1"));

        List<Menu> menus = new ArrayList<>();

        Menu mode = new Menu("mode", info.getString("pc.mode", ""))
                .add("Mirror — show a copy of one PC monitor", "mirror")
                .add(extendOk ? "Extend — the tablet is an extra monitor (slow for now)"
                        : "Extend — not installed on the PC (setup/install-evdi.sh)", "extend");
        menus.add(mode);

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

        menus.add(new Menu("touch_input", info.getString("pc.touch_input", ""))
                .add("Mouse — tap = click, hold = right click, two fingers = scroll", "mouse")
                .add("Touch — a real touch screen, for touch-aware apps", "touch"));

        String[] titles = {"Mode", "Monitor to mirror (mirror mode)", "Size of the extra monitor (extend mode)",
                "Where the extra monitor goes (extend mode)", "Touch style"};

        float dp = a.getResources().getDisplayMetrics().density;
        LinearLayout list = new LinearLayout(a);
        list.setOrientation(LinearLayout.VERTICAL);
        int pad = (int) (20 * dp);
        list.setPadding(pad, (int) (8 * dp), pad, 0);

        for (int i = 0; i < menus.size(); i++) {
            Menu m = menus.get(i);
            TextView t = new TextView(a);
            t.setText(titles[i]);
            t.setTypeface(Typeface.DEFAULT_BOLD);
            t.setTextSize(16);
            t.setPadding(0, (int) (14 * dp), 0, (int) (2 * dp));
            list.addView(t);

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
            list.addView(sp, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT));
        }

        String note = info.getString("in_use", "");
        if (!note.isEmpty()) {
            TextView t = new TextView(a);
            t.setText(note);
            t.setTextSize(14);
            t.setPadding(0, (int) (16 * dp), 0, 0);
            list.addView(t);
        }
        TextView hint = new TextView(a);
        hint.setText("Open this screen with Back or a three-finger tap. Saving reconnects in a moment.");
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
        return note;
    }

    private SettingsDialog() { }
}
