// The alerts' CSS, one lazy chunk of CSS only: the toast's (toast.css: the session toast in
// ui/Alerts.tsx and the forecaster's ui/UsageToast.tsx) and the attention queue's (queue.css). Not
// at first paint, so not in the main CSS (K7; scripts/k7.mjs). main.ts preloads it in the first
// idle time after startup (alerts are common, and a toast must rise styled); the toast and the
// queue also ask for it as they show (ui/alerts-lazy.ts), in case one comes first.
import { adoptCss } from './adopt-css';
import queue from './queue.css?inline';
import toast from './toast.css?inline';

adoptCss('toast', toast);
adoptCss('queue', queue);
