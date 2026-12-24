// Autoscan tuning. Open the camera with ?debug=1 to see the live metrics and adjust these.

/** Width of the analysed (downscaled) guide region, in pixels. */
export const ANALYSIS_WIDTH = 160;
/** Frames analysed per second. */
export const ANALYSIS_FPS = 10;
/** Sobel gradient magnitude above which a pixel counts as an edge. */
export const EDGE_GRADIENT = 40;
/** Fraction of edge pixels from which the box holds a card (an empty table has few edges). */
export const PRESENT_MIN_EDGES = 0.06;
/** Once a card is seen, the box counts as empty only below this fraction (hysteresis against flicker). */
export const PRESENT_EXIT_EDGES = 0.04;
/** Laplacian variance / intensity variance from which the image is sharp enough to send. It only keeps out a picture
 *  far out of focus: the recognition reads the card's coarse shapes and copes with a soft one. Measured live: a card
 *  on a hand-held phone 0.19-0.31; a card held still before a fixed-focus webcam (Logitech C270) 0.07-0.23, which the
 *  server recognizes; a card box-blurred 13x13 at the analysis size 0.04 (synthetic test cards score ≈ 4). At 0.15
 *  the webcam never held 5 sharp frames in a row and never shot. */
export const SHARP_MIN = 0.05;
/** Mean absolute difference from the previous frame (0-255, after the best shift up to MOTION_SHIFT) up to which the
 *  picture is still. Measured on a hand-held phone: 2-7 holding still, 9-25 moving; at 6, readings of 6.9-7.2 kept
 *  restarting the steady wait. A card held by hand before a fixed webcam measured 3.5-32 unshifted. */
export const STILL_MAX = 8;
/** How far (pixels of the analysed image) a frame may be shifted over the previous one and still count as still: a
 *  card held by hand before a webcam trembles by a pixel or two, and a scene that only slid that much is not moving. */
export const MOTION_SHIFT = 3;
/** Frames in a row that may be moving while steadying before the wait starts over: one tremor does not reset it. */
export const STEADY_WOBBLES = 1;
/** How far (pixels of the analysed image) the camera may drift over the same card and still count as the same scene. */
export const ALIGN_SHIFT = 6;
/** Realigned mean difference (0-255, see alignedDiff) from which the box shows another scene than the last photo
 *  (or than the empty background). Measured on a hand-held phone: same card drifting 4-16, card taken away 29-69. */
export const CHANGE_MIN = 22;
/** How long card + focus + stillness must hold before shooting, in ms. */
export const STEADY_MS = 500;
/** How long the box must stay empty before the same card may be shot again, in ms. */
export const EMPTY_MS = 300;
