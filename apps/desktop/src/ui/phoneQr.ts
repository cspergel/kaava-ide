// The pairing QR (its own chunk, loaded only when a pairing sheet shows one; the phone companion
// plan, question 13: "a QR encoder in the desktop's lazy chunk"). `uqr` (MIT) makes the matrix;
// this draws it as one SVG path, so the page needs no image and no inner HTML.
import { encode } from 'uqr';

/** The QR for `text` as an SVG path in module units, with a quiet zone of 4. */
export function qrPath(text: string): { size: number; d: string } {
  const qr = encode(text, { ecc: 'M', border: 4 });
  let d = '';
  qr.data.forEach((row, y) => {
    row.forEach((dark, x) => {
      if (dark) d += `M${x} ${y}h1v1h-1z`;
    });
  });
  return { size: qr.size, d };
}
