package io.github.dkane00.tabletdisplay;

/**
 * Turns what an on-screen keyboard does into keys for the PC. A keyboard may
 * keep rewriting the word being typed ("composing"); the PC already has the old
 * version, so send backspaces for the part that changed and then the new part.
 * Plain Java, no Android classes.
 */
final class TypedText {
    private String composing = "";

    /** The word being typed is now this. Returns what to type on the PC. */
    String compose(String text) {
        String keys = change(composing, text);
        composing = text;
        return keys;
    }

    /** This text is final (it replaces the word being typed). */
    String commit(String text) {
        String keys = change(composing, text);
        composing = "";
        return keys;
    }

    /** The word being typed stays as it is. */
    void finish() {
        composing = "";
    }

    private static String change(String old, String now) {
        int same = 0;
        while (same < old.length() && same < now.length() && old.charAt(same) == now.charAt(same)) same++;
        if (same > 0 && Character.isHighSurrogate(old.charAt(same - 1))) same--;
        StringBuilder keys = new StringBuilder();
        for (int i = old.codePointCount(same, old.length()); i > 0; i--) keys.append('\b');
        return keys.append(now.substring(same)).toString();
    }
}
