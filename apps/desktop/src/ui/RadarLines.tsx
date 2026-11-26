// The collision radar's lines (the radar plan, Task 8), one lazy chunk: the rail card's line
// (RailCollision.tsx), the queue's Collisions group and the pill's count (QueueCollisions.tsx), and
// the strips' placer above the terminals (collisionStrip.ts), with what they show
// (state/collisionViews.ts) and the line's CSS (radar.css). None of it runs while nothing has
// collided, so none of it is in the main bundle (K7; scripts/k7.mjs): main.ts loads this the first
// time the book holds a collision (ui/radar-lazy.ts), and the rail, the queue and the pill draw it
// from then on. Evaluating it puts its parts in `radarChunk`.
import { adoptCss } from './adopt-css';
import css from './radar.css?inline';
import { CollisionStrips } from './collisionStrip';
import { PillCollisions, QueueCollisions, queueCollisions } from './QueueCollisions';
import { RailCollision } from './RailCollision';
import { radarChunk } from './radar-lazy';

export { CollisionStrips } from './collisionStrip';
export { bannerFor, fileName, offered, queueItems, railLineFor } from '../state/collisionViews';

/** The parts the main bundle draws once the chunk is in. */
export interface RadarUi {
  RailCollision: typeof RailCollision;
  QueueCollisions: typeof QueueCollisions;
  PillCollisions: typeof PillCollisions;
  queueCollisions: typeof queueCollisions;
  CollisionStrips: typeof CollisionStrips;
}

export const radarUi: RadarUi = { RailCollision, QueueCollisions, PillCollisions, queueCollisions, CollisionStrips };

adoptCss('radar', css);
radarChunk.value = radarUi;
