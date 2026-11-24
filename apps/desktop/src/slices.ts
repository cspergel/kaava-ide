// A large frame for a hidden tab (a snapshot drawn in the background) is written to xterm.js in
// slices, so that its parse yields to the tab shown: xterm.js parses one write without a break,
// and yields between writes once it has parsed for about 12 ms (its WriteBuffer).

/** About how much a slice holds. */
export const SLICE_BYTES = 64 * 1024;

/**
 * `data` cut into slices of at least `size` bytes, each ending just after a line feed (or at the
 * end). A line feed lies between whole characters, so the slices parse exactly as the whole
 * would: xterm.js 6.0.0's decoder drops a UTF-8 character cut between two writes after a 0x80
 * byte (utf8-split.test.ts), and nothing else it keeps depends on where a write ends. A frame
 * with no line feed past `size` stays whole from there. Views of `data`: nothing is copied.
 */
export function sliceAtLineEnds(data: Uint8Array, size = SLICE_BYTES): Uint8Array[] {
  const slices: Uint8Array[] = [];
  let start = 0;
  while (data.length - start > size) {
    const lf = data.indexOf(0x0a, start + size - 1);
    if (lf < 0) break;
    slices.push(data.subarray(start, lf + 1));
    start = lf + 1;
  }
  if (start < data.length || slices.length === 0) slices.push(data.subarray(start));
  return slices;
}
