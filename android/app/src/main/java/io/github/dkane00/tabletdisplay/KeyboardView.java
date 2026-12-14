package io.github.dkane00.tabletdisplay;

import android.content.Context;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/**
 * An invisible view the tablet's on-screen keyboard types into. Nothing is kept
 * here: every key goes straight on to the PC. Enter, Backspace, Tab and the
 * arrows travel as control characters (see linux/src/session.rs).
 */
final class KeyboardView extends View {
    interface Sink {
        void type(String keys);
    }

    private final Sink sink;
    private final TypedText typed = new TypedText();

    KeyboardView(Context context, Sink sink) {
        super(context);
        this.sink = sink;
        setFocusable(true);
        setFocusableInTouchMode(true);
    }

    void show() {
        requestFocus();
        imm().showSoftInput(this, 0);
    }

    void hide() {
        typed.finish();
        imm().hideSoftInputFromWindow(getWindowToken(), 0);
    }

    private InputMethodManager imm() {
        return (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo info) {
        typed.finish();
        // "Visible password": plain keys, no predictions, and nothing is learned.
        info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN
                | EditorInfo.IME_ACTION_NONE;
        return new BaseInputConnection(this, false) {
            @Override
            public boolean commitText(CharSequence text, int cursor) {
                send(typed.commit(text.toString()));
                return true;
            }

            @Override
            public boolean setComposingText(CharSequence text, int cursor) {
                send(typed.compose(text.toString()));
                return true;
            }

            @Override
            public boolean finishComposingText() {
                typed.finish();
                return true;
            }

            @Override
            public boolean deleteSurroundingText(int before, int after) {
                typed.finish();
                StringBuilder keys = new StringBuilder();
                for (int i = 0; i < Math.min(before, 200); i++) keys.append('\b');
                for (int i = 0; i < Math.min(after, 200); i++) keys.append('\u007f');
                send(keys.toString());
                return true;
            }

            @Override
            public boolean deleteSurroundingTextInCodePoints(int before, int after) {
                return deleteSurroundingText(before, after);
            }

            @Override
            public boolean performEditorAction(int action) {
                send("\n");
                return true;
            }

            @Override
            public boolean sendKeyEvent(KeyEvent event) {
                if (event.getAction() == KeyEvent.ACTION_DOWN) key(event);
                return true;
            }
        };
    }

    /** A real keyboard attached to the tablet types on the PC too. */
    @Override
    public boolean onKeyDown(int code, KeyEvent event) {
        return key(event) || super.onKeyDown(code, event);
    }

    private boolean key(KeyEvent event) {
        String keys;
        switch (event.getKeyCode()) {
            case KeyEvent.KEYCODE_DEL: keys = "\b"; break;
            case KeyEvent.KEYCODE_FORWARD_DEL: keys = "\u007f"; break;
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER: keys = "\n"; break;
            case KeyEvent.KEYCODE_TAB: keys = "\t"; break;
            case KeyEvent.KEYCODE_DPAD_LEFT: keys = "\u001c"; break;
            case KeyEvent.KEYCODE_DPAD_RIGHT: keys = "\u001d"; break;
            case KeyEvent.KEYCODE_DPAD_UP: keys = "\u001e"; break;
            case KeyEvent.KEYCODE_DPAD_DOWN: keys = "\u001f"; break;
            default:
                int c = event.getUnicodeChar();
                if (c == 0 || Character.isISOControl(c)) return false;
                keys = new String(Character.toChars(c));
        }
        typed.finish();
        send(keys);
        return true;
    }

    private void send(String keys) {
        if (!keys.isEmpty()) sink.type(keys);
    }
}
