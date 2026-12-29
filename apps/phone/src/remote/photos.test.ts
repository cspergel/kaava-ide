// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Client, Refusal } from './client';
import { bits, item, pictured } from './talk';
import { clock, fitted, jpeg, MAX_BYTES, moments, MOST, Photos, videoWords } from './photos';

describe('what a photo is made into', () => {
  it('its longest side is cut to the edge, and a small one stays as it is', () => {
    expect(fitted(4032, 3024, 2000)).toEqual([2000, 1500]);
    expect(fitted(1290, 2796, 2000)).toEqual([923, 2000]);
    expect(fitted(640, 480, 2000)).toEqual([640, 480]);
    expect(fitted(5000, 1, 2000)).toEqual([2000, 1]);
  });
  it('is made coarser, then smaller, until it fits', () => {
    const made: string[] = [];
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ fillRect() {}, drawImage() {} } as never);
    // As large as its area and quality say.
    vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockImplementation(function (this: HTMLCanvasElement, _t, q) {
      made.push(`${this.width}x${this.height}@${q}`);
      return `data:image/jpeg;base64,${'A'.repeat(Math.round((this.width * this.height * Number(q)) / 1000))}`;
    });
    const src = document.createElement('canvas');
    expect(jpeg(src, 4000, 4000, 1300).length).toBe(1463);
    expect(made).toEqual(['2000x2000@0.85', '2000x2000@0.65', '1500x1500@0.85', '1500x1500@0.65']);
    expect(() => jpeg(src, 4000, 4000, 0)).toThrow();
  });
  it('a video gives a few stills, in order, none at its ends', () => {
    expect(moments(8)).toEqual([1, 3, 5, 7]);
    expect(moments(60)).toHaveLength(6);
    expect(Math.max(...moments(60))).toBeLessThan(60);
    expect([clock(8.2), clock(75)]).toEqual(['0:08', '1:15']);
  });
  it('the words say which pictures are its stills', () => {
    const p = (n: number): unknown[] => Array(n).fill(0);
    expect(videoWords([{ secs: null, pics: p(1) }])).toBe('');
    expect(videoWords([{ secs: 8, pics: p(4) }])).toBe('(The pictures are stills from a 0:08 video, in order.)');
    expect(videoWords([{ secs: null, pics: p(1) }, { secs: 61, pics: p(6) }, { secs: null, pics: p(1) }])).toBe('(Pictures 2 to 7 are stills from a 1:01 video, in order.)');
  });
});

describe('a message with pictures, read back', () => {
  it('has the words without their marks or paths, and how many there were', () => {
    expect(pictured('[Image #1] [Image #2] What is this?')).toEqual({ text: 'What is this?', pics: 2 });
    expect(pictured('C:\\Users\\a b\\AppData\\Local\\Kaava\\photos\\20261229-160000-0a1b2c3d.jpg look')).toEqual({ text: 'look', pics: 1 });
    expect(pictured('see C:\\shop\\photos\\cat.jpg')).toEqual({ text: 'see C:\\shop\\photos\\cat.jpg', pics: 0 });
    expect(bits([item({ kind: 'you', text: '[Image #1]' })!])).toMatchObject([{ kind: 'you', text: '', pics: 1 }]);
    expect(item({ kind: 'said', text: '[Image #1] shows a cat' })).toMatchObject({ text: '[Image #1] shows a cat' });
  });
});

describe('the tray', () => {
  let puts: Array<(name: string | null, why?: Refusal | 'late') => void>;
  let said: string[];
  let c: { live: boolean; photo: Client['photo'] };
  let p: Photos;
  const file = (type = 'image/png'): File => new File(['x'], 'x', { type });
  const names = ['a.jpg', 'b.jpg'];
  beforeEach(() => {
    puts = [];
    said = [];
    c = { live: true, photo: (_d, done) => (puts.push(done), true) };
    p = new Photos(c as Client, (w) => said.push(w), () => {});
    vi.stubGlobal('createImageBitmap', async () => ({ width: 40, height: 30 }));
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ fillRect() {}, drawImage() {} } as never);
    vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockReturnValue('data:image/jpeg;base64,/9j/2Q==');
  });
  afterEach(() => void vi.unstubAllGlobals());

  it('sends one at a time, and is ready once the PC has them all', async () => {
    await p.add('1', [file(), file()]);
    expect([puts.length, p.state('1'), p.state('2')]).toEqual([1, 'wait', 'none']);
    puts[0]('a.jpg');
    expect([puts.length, p.state('1')]).toEqual([2, 'wait']);
    puts[1]('b.jpg');
    expect(p.state('1')).toBe('ready');
    const t = p.take('1');
    expect([t.names, p.state('1'), p.any]).toEqual([names, 'none', false]);
    t.went('has');
    expect(p.any).toBe(false);
  });
  it('gives them back when the message did not go, and sends them again when the PC no longer has them', async () => {
    await p.add('1', [file()]);
    puts[0]('a.jpg');
    p.take('1').went('asking');
    expect([p.state('1'), puts.length]).toEqual(['ready', 1]);
    p.take('1').went('no_photo');
    expect([p.state('1'), puts.length]).toEqual(['wait', 2]);
    puts[1]('b.jpg');
    expect(p.take('1').names).toEqual(['b.jpg']);
  });
  it('goes on by itself after a drop; what the PC refuses is taken off with a word', async () => {
    await p.add('1', [file()]);
    c.live = false;
    puts[0](null, 'late');
    expect([puts.length, p.state('1')]).toEqual([1, 'wait']);
    c.live = true;
    p.pump();
    expect(puts.length).toBe(2);
    puts[1](null, 'no_photo');
    expect([p.any, said]).toEqual([false, ["The PC didn't take that photo. Add it again."]]);
  });
  it('takes ten at most, and says what it could not read', async () => {
    await p.add('1', Array.from({ length: MOST + 1 }, () => file()));
    expect(p.of('1')).toHaveLength(MOST);
    expect(said).toEqual([`One message takes ${MOST} pictures at most. A video counts as up to 6.`]);
    vi.stubGlobal('createImageBitmap', async () => Promise.reject(new Error('no')));
    vi.stubGlobal('Image', class { decode = async (): Promise<void> => Promise.reject(new Error('no')); });
    await p.add('2', [file()]);
    expect([p.of('2').length, said[1]]).toEqual([0, "This phone couldn't read that photo."]);
  });
  it('each can be taken off', async () => {
    await p.add('1', [file(), file()]);
    const [first] = p.els('1');
    first.querySelector('button')!.click();
    expect(p.of('1')).toHaveLength(1);
    expect(first.getAttribute('aria-label')).toBe('Photo 1, on its way to the PC');
  });
  it('the most bytes are what one message of the channel can hold', () => {
    expect(Math.ceil(MAX_BYTES / 3) * 4 + 200).toBeLessThan(2 << 20);
  });
});
