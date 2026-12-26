/**
 * Virtual time and activity tracking. App timers never wait in real time: when the page has
 * nothing left to do, the driver jumps straight to the next timer.
 */
import { isHtml } from './dom';

interface Timer {
  id: number;
  due: number;
  every: number | undefined;
  run: (now: number) => void;
}

declare global {
  var __tunnerNow: string | null | undefined;
}

const EPOCH = Date.parse(globalThis.__tunnerNow ?? '2026-01-15T10:00:00Z');
const RealDate = Date;
const realNow = performance.now.bind(performance);
export const realTimeout = globalThis.setTimeout.bind(globalThis);
const realInterval = globalThis.setInterval.bind(globalThis);
export const realFetch = globalThis.fetch.bind(globalThis);

const timers = new Map<number, Timer>();
let now = 0;
let nextId = 1;
let inflight = 0;
let activity = 0;

export function elapsedReal(since: number): number {
  return realNow() - since;
}

export function startReal(): number {
  return realNow();
}

/** Yield one macrotask without the 4 ms clamp that nested timeouts get. */
const channel = new MessageChannel();
const waiting: Array<() => void> = [];
channel.port1.addEventListener('message', () => waiting.shift()?.());
channel.port1.start();
async function tick(): Promise<void> {
  await new Promise<void>((resolve) => {
    waiting.push(resolve);
    channel.port2.postMessage(0);
  });
}

async function pause(ms: number): Promise<void> {
  await new Promise<void>((resolve) => {
    realTimeout(resolve, ms);
  });
}

async function track<T>(work: Promise<T>): Promise<T> {
  inflight += 1;
  try {
    return await work;
  } finally {
    inflight -= 1;
    activity += 1;
  }
}

function add(run: (now: number) => void, delay: unknown, repeat: boolean): number {
  const wait = Math.max(Number(delay) || 0, repeat ? 1 : 0);
  const id = nextId;
  nextId += 1;
  timers.set(id, { id, due: now + wait, every: repeat ? wait : undefined, run });
  return id;
}

function nextTimer(): Timer | undefined {
  let first: Timer | undefined;
  for (const timer of timers.values()) {
    if (first === undefined || timer.due < first.due) {
      first = timer;
    }
  }
  return first;
}

function fire(timer: Timer): void {
  now = Math.max(now, timer.due);
  if (timer.every === undefined) {
    timers.delete(timer.id);
  } else {
    timer.due = now + timer.every;
  }
  activity += 1;
  timer.run(now);
}

const realFrame = globalThis.requestAnimationFrame.bind(globalThis);

/** Jump CSS animations to their end. Endless ones, such as spinners, are left alone. */
async function finishAnimations(): Promise<boolean> {
  const running = document.getAnimations().filter((animation) => {
    const end = animation.effect?.getComputedTiming().endTime;
    return animation.playState === 'running' && typeof end === 'number' && Number.isFinite(end);
  });
  if (running.length === 0) {
    return false;
  }
  for (const animation of running) {
    animation.finish();
  }
  // Their end events arrive with the next frame, and apps often remove elements on them.
  await new Promise<void>((resolve) => {
    realFrame(() => {
      resolve();
    });
    realTimeout(resolve, 60);
  });
  return true;
}

/** Let page time follow real time, for a person using the page while a flow is recorded. */
export function live(): void {
  let last = realNow();
  realInterval(() => {
    const at = realNow();
    const horizon = now + (at - last);
    last = at;
    // Timers set by these ones wait for the next round, so a loop of zero delays cannot hang.
    const newest = nextId;
    for (const timer of [...timers.values()].toSorted((a, b) => a.due - b.due)) {
      if (timer.id < newest && timer.due <= horizon && timers.has(timer.id)) {
        fire(timer);
      }
    }
    now = Math.max(now, horizon);
  }, 8);
}

/** Wait until requests, rendering and timers due within `budget` virtual ms are finished. */
export async function settle(budget: number, realLimit = 5000): Promise<void> {
  const started = realNow();
  const horizon = now + budget;
  let quiet = 0;
  let seen = activity;
  while (quiet < 4) {
    if (realNow() - started > realLimit) {
      throw new Error(`the page was still busy after ${realLimit} ms (${inflight} open requests)`);
    }
    await (inflight > 0 || document.readyState !== 'complete' ? pause(1) : tick());
    if (inflight > 0 || document.readyState !== 'complete' || seen !== activity) {
      seen = activity;
      quiet = 0;
      continue;
    }
    quiet += 1;
    if (quiet === 3 && (await finishAnimations())) {
      quiet = 0;
      continue;
    }
    const timer = nextTimer();
    if (quiet === 4 && timer !== undefined && timer.due <= horizon) {
      fire(timer);
      quiet = 0;
    }
  }
}

/** Retry `check` until it returns undefined, moving virtual time forward only while blocked. */
export async function until(
  check: () => string | undefined,
  budget = 5000,
): Promise<string | undefined> {
  const horizon = now + budget;
  let grace = 0;
  for (;;) {
    const problem = check();
    if (problem === undefined) {
      return undefined;
    }
    const timer = nextTimer();
    if (timer !== undefined && timer.due <= horizon) {
      fire(timer);
      await settle(0);
    } else if (grace < 10) {
      // Work the driver cannot see (workers, IndexedDB, dynamic import) gets a little real time.
      grace += 1;
      await pause(20);
    } else {
      return problem;
    }
  }
}

type Callback = ((...args: Array<unknown>) => void) | string;

function schedule(repeat: boolean, handler: Callback, delay: unknown, args: Array<unknown>): number {
  const run = (): void => {
    if (typeof handler === 'function') {
      handler(...args);
    }
  };
  return add(run, delay, repeat);
}

function cancel(id: unknown): void {
  timers.delete(Number(id));
}

async function never(): Promise<Response> {
  return await new Promise<Response>(() => {
    // Left open on purpose: the page is about to be replaced.
  });
}

/** Cut the page off from the server so nothing from this flow reaches the next one. */
export function seal(): void {
  timers.clear();
  Object.assign(globalThis, { fetch: never, setTimeout: () => 0, setInterval: () => 0 });
  XMLHttpRequest.prototype.send = () => undefined;
  navigator.sendBeacon = () => true;
}

function patchTimers(): void {
  Object.assign(globalThis, {
    setTimeout: (handler: Callback, delay?: unknown, ...args: Array<unknown>) => schedule(false, handler, delay, args),
    setInterval: (handler: Callback, delay?: unknown, ...args: Array<unknown>) => schedule(true, handler, delay, args),
    clearTimeout: cancel,
    clearInterval: cancel,
    requestAnimationFrame: (callback: FrameRequestCallback) => add(callback, 16, false),
    cancelAnimationFrame: cancel,
  });
  performance.now = () => now;
  // Whole milliseconds, as browsers give: apps turn this into a BigInt.
  RealDate.now = () => EPOCH + Math.floor(now);
  globalThis.Date = new Proxy(RealDate, {
    construct: (Target, args: [] | [number, number]) =>
      args.length === 0 ? new Target(EPOCH + now) : new Target(...args),
    apply: () => new RealDate(EPOCH + now).toString(),
  });
  let seed = 1;
  Math.random = () => {
    seed = (seed * 48_271) % 2_147_483_647;
    return seed / 2_147_483_647;
  };
}

/** Count a method's promise as page activity until it settles. */
function tracked<This, Args extends Array<unknown>, Result>(
  method: (this: This, ...args: Args) => Promise<Result>,
): (this: This, ...args: Args) => Promise<Result> {
  return async function patched(this: This, ...args: Args): Promise<Result> {
    return await track(method.apply(this, args));
  };
}

function patchNetwork(): void {
  globalThis.fetch = Object.assign(
    async (...args: Parameters<typeof fetch>) => await track(realFetch(...args)),
    globalThis.fetch,
  );
  const body = Response.prototype;
  body.json = tracked(body.json);
  body.text = tracked(body.text);
  body.blob = tracked(body.blob);
  body.arrayBuffer = tracked(body.arrayBuffer);
  body.formData = tracked(body.formData);
  const reader = ReadableStreamDefaultReader.prototype;
  Object.assign(reader, { read: tracked(reader.read) });
  const { send } = XMLHttpRequest.prototype;
  XMLHttpRequest.prototype.send = function patched(data) {
    inflight += 1;
    this.addEventListener('loadend', () => {
      inflight -= 1;
      activity += 1;
    });
    send.call(this, data);
  };
}

export function install(): void {
  patchTimers();
  patchNetwork();
  new MutationObserver(() => {
    activity += 1;
    // Browsers drop focus from a disabled control at the next paint. Do it now, so the result
    // does not depend on whether a paint happened before the control was enabled again.
    const { activeElement } = document;
    if (isHtml(activeElement) && activeElement.matches(':disabled')) {
      activeElement.blur();
    }
  }).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
}
