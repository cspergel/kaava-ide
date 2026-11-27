// The QR scanner inside the app (its own chunk; the phone companion plan, §2.2; Task 6): the back
// camera, a frame looked at every 250 ms by the browser's BarcodeDetector where it has one, else by
// the app's own small decoder (qr/decode.ts, a chunk of its own: Task 0's spike found none on iOS).
// The camera stops when a code is read, when the scanner closes, and when the page is hidden. Only
// a pairing link is taken (run.ts checks its fragment); anything else keeps scanning.
import { useEffect, useRef, useState } from 'preact/hooks';

type Detector = { detect(source: CanvasImageSource): Promise<Array<{ rawValue: string }>> };
type DetectorClass = new (o: { formats: string[] }) => Detector;

const EVERY_MS = 250;

export function QrScan({ onResult, onClose }: { onResult: (text: string) => void; onClose: () => void }) {
  const video = useRef<HTMLVideoElement>(null);
  const [words, setWords] = useState('Starting the camera…');
  useEffect(() => {
    let stream: MediaStream | null = null;
    let timer: ReturnType<typeof setInterval> | null = null;
    let stopped = false;
    const stop = (): void => {
      stopped = true;
      if (timer) clearInterval(timer);
      for (const t of stream?.getTracks() ?? []) t.stop();
      stream = null;
    };
    const onHide = (): void => {
      if (document.visibilityState === 'hidden') {
        stop();
        onClose();
      }
    };
    document.addEventListener('visibilitychange', onHide);
    void (async () => {
      try {
        stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' }, audio: false });
      } catch {
        setWords("The camera isn't available here: type the code instead.");
        return;
      }
      if (stopped || !video.current) return stop();
      video.current.srcObject = stream;
      await video.current.play().catch(() => {});
      setWords('Point the camera at the QR on the PC.');
      const Native = (globalThis as unknown as { BarcodeDetector?: DetectorClass }).BarcodeDetector;
      const native = Native ? new Native({ formats: ['qr_code'] }) : null;
      const own = native ? null : await import('../qr/decode');
      const canvas = document.createElement('canvas');
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      let busy = false;
      timer = setInterval(() => {
        const v = video.current;
        if (busy || stopped || !v || v.videoWidth === 0) return;
        busy = true;
        void (async () => {
          let text: string | null = null;
          if (native) text = (await native.detect(v).catch(() => []))[0]?.rawValue ?? null;
          else if (own && ctx) {
            // At most 640 px across: enough for a QR on a screen, and quick per frame.
            const scale = Math.min(1, 640 / v.videoWidth);
            canvas.width = Math.round(v.videoWidth * scale);
            canvas.height = Math.round(v.videoHeight * scale);
            ctx.drawImage(v, 0, 0, canvas.width, canvas.height);
            text = own.decodeQr(ctx.getImageData(0, 0, canvas.width, canvas.height));
          }
          busy = false;
          if (text && !stopped && /#pair=v1\./.test(text)) {
            stop();
            onResult(text);
          }
        })();
      }, EVERY_MS);
    })();
    return () => {
      document.removeEventListener('visibilitychange', onHide);
      stop();
    };
  }, []);
  return (
    <div class="scan">
      <video ref={video} class="scan-video" muted playsInline aria-label="The camera's view" />
      <p class="note" role="status">
        {words}
      </p>
      <button type="button" class="act" onClick={onClose}>
        Stop scanning
      </button>
    </div>
  );
}
