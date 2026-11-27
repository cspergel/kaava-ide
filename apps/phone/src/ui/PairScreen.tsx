// The phone's pairing screen (its own chunk; the phone companion plan, §2.2, CP5; Task 6): shown
// while this phone has no pairing. Two ways in, both always offered where they can work:
// - **the typed code**, 10 characters from the PC's Customize → Phone → Pair a phone (Task 0's
//   spike: an in-app browser may have no camera and no BarcodeDetector, so this always works);
// - **Scan the QR**, the camera inside the app (the QR scanner is a chunk of its own), for the
//   installed app; outside it, the phone's own camera opens the QR's link, which pairs at once.
// Then the six digits, which the PC shows too: Pair is pressed there, never here.
import { useState } from 'preact/hooks';
import { formatCode, normalizeCode } from '../channel/pairing';
import type { Link } from '../channel/run';
import { useChunk } from './lazy';

const scanChunk = { mod: null as typeof import('./QrScan') | null };

export function PairScreen({ link, camera }: { link: Link; camera: boolean }) {
  const s = link.state.value;
  const [typed, setTyped] = useState('');
  const [scanning, setScanning] = useState(false);
  const code = normalizeCode(typed);
  if (s.kind === 'pairing') {
    return (
      <section class="pair" aria-labelledby="pair-title">
        <h2 id="pair-title">Pairing with the PC</h2>
        {s.sas ? (
          <>
            <p class="pair-sas" data-sas>
              <span class="pair-sas-digits">{`${s.sas.slice(0, 3)} ${s.sas.slice(3)}`}</span>
            </p>
            <p>Check that the PC shows the same six digits, then press <strong>Pair</strong> on the PC. Nothing is paired until you do.</p>
          </>
        ) : (
          <p role="status">Checking the code with the PC…</p>
        )}
      </section>
    );
  }
  return (
    <section class="pair" aria-labelledby="pair-title">
      <h2 id="pair-title">Pair this phone</h2>
      <p class="note">On the PC, open Kaava: Customize, then Phone, then Pair a phone.</p>
      {s.kind === 'unpaired' && s.words ? (
        <p class="pair-words" role="alert">
          {s.words}
        </p>
      ) : null}
      <form
        class="pair-code"
        onSubmit={(e) => {
          e.preventDefault();
          if (code) void link.pairWith('code', new TextEncoder().encode(code));
        }}
      >
        <label for="pair-code-input">The code the PC shows</label>
        <input
          id="pair-code-input"
          value={typed}
          maxLength={13}
          autocomplete="off"
          autocapitalize="characters"
          spellcheck={false}
          inputMode="text"
          placeholder="ABCDE-FGHJK"
          onInput={(e) => setTyped(e.currentTarget.value)}
        />
        <button type="submit" class="act go" disabled={!code}>
          Pair with {code ? formatCode(code) : 'the code'}
        </button>
      </form>
      {camera ? (
        scanning ? (
          <ScanSlot link={link} onClose={() => setScanning(false)} />
        ) : (
          <button type="button" class="act" onClick={() => setScanning(true)}>
            Scan the QR
          </button>
        )
      ) : (
        <p class="note">No camera here: type the code, or open the QR with the phone's own camera.</p>
      )}
    </section>
  );
}

function ScanSlot({ link, onClose }: { link: Link; onClose: () => void }) {
  const chunk = useChunk(() => import('./QrScan'), true, scanChunk);
  if (!chunk.mod) return <p class="note">{chunk.failed ? "Couldn't load the scanner: type the code instead." : 'Loading…'}</p>;
  return <chunk.mod.QrScan onResult={(url) => void link.pairWithUrl(url).then((ok) => (ok ? onClose() : undefined))} onClose={onClose} />;
}
