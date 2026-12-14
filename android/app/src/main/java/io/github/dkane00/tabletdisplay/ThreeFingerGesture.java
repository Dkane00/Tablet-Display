package io.github.dkane00.tabletdisplay;

/**
 * Recognises what three fingers did: a double tap (opens Settings), a swipe
 * left or right (mirrors the next monitor) or up or down (keyboard). Plain Java, no Android classes.
 *
 * Feed it every touch event of the picture. A "gesture" lasts from the first
 * finger down to the last finger up.
 */
final class ThreeFingerGesture {
    enum Result { NONE, DOUBLE_TAP, SWIPE_LEFT, SWIPE_RIGHT, SWIPE_UP, SWIPE_DOWN }

    /** A tap is over (all fingers up) within this long of the first finger. */
    private static final long TAP_MS = 500;
    /** Longest pause between the two taps. */
    private static final long BETWEEN_TAPS_MS = 500;

    /** Fingers may wobble this far and still count as a tap. */
    private final float tapSlop;
    /** The fingers' middle must travel this far to be a swipe. */
    private final float swipeDistance;

    private boolean active;      // three or more fingers have been down
    private boolean moved;       // too far to be a tap
    private boolean swiped;      // already reported
    private int fingers;         // how many the start point was measured with
    private float startX, startY;
    private long gestureStart;
    private long lastTapEnd = -1;

    ThreeFingerGesture(float tapSlop, float swipeDistance) {
        this.tapSlop = tapSlop;
        this.swipeDistance = swipeDistance;
    }

    /** True once a third finger has landed, until the next gesture starts. */
    boolean active() {
        return active;
    }

    /** The first finger landed. */
    void start(long time) {
        active = moved = swiped = false;
        fingers = 0;
        gestureStart = time;
    }

    /**
     * The fingers changed or moved: how many are down, and their middle.
     * Fewer than three (fingers on their way up) changes nothing.
     */
    Result update(int count, float x, float y) {
        if (count < 3) return Result.NONE;
        active = true;
        if (count != fingers) { // another finger moves the middle: measure from here
            fingers = count;
            startX = x;
            startY = y;
            return Result.NONE;
        }
        float dx = x - startX, dy = y - startY;
        if (Math.abs(dx) > tapSlop || Math.abs(dy) > tapSlop) moved = true;
        if (!swiped && Math.abs(dx) >= swipeDistance && Math.abs(dx) > 1.5f * Math.abs(dy)) {
            swiped = true;
            return dx < 0 ? Result.SWIPE_LEFT : Result.SWIPE_RIGHT;
        }
        if (!swiped && Math.abs(dy) >= swipeDistance && Math.abs(dy) > 1.5f * Math.abs(dx)) {
            swiped = true;
            return dy < 0 ? Result.SWIPE_UP : Result.SWIPE_DOWN;
        }
        return Result.NONE;
    }

    /** The last finger lifted. */
    Result end(long time) {
        boolean tap = active && !moved && time - gestureStart < TAP_MS;
        if (!tap) {
            lastTapEnd = -1;
            return Result.NONE;
        }
        if (lastTapEnd >= 0 && gestureStart - lastTapEnd <= BETWEEN_TAPS_MS) {
            lastTapEnd = -1;
            return Result.DOUBLE_TAP;
        }
        lastTapEnd = time;
        return Result.NONE;
    }

    /** Android took the gesture away. */
    void cancel() {
        lastTapEnd = -1;
    }
}
