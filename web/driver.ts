/** Runs a whole flow inside the page, so steps cost no round trip to the runner. */
import { install, live, realFetch, seal, settle, startReal, elapsedReal, until } from './clock';
import { choose, isHtml, isInput, isRecord, isSelect, isTextArea } from './dom';
import type { Json } from './dom';
import { aim, check, watch } from './record';
import type { Box, Recorded } from './record';
import { describeMissing, find, issues, outline } from './tree';

interface Step {
  do: 'open' | 'click' | 'fill' | 'select' | 'press' | 'see' | 'not_see' | 'value' | 'db';
  arg: Json;
  line: number;
}
/** What the page tells the runner. */
interface Message {
  boot?: true;
  acting?: number;
  step?: number;
  ms?: number;
  outline?: string;
  target?: Box | undefined;
  issues?: Array<string>;
  input?: { click: { x: number; y: number } } | { text: string } | { key: string };
  failed?: number;
  error?: string;
  done?: true;
  recorded?: Recorded;
}

declare global {
  var __tunnerSend: ((message: string) => void) | undefined;
  var __tunnerFlow: number | undefined;
  var __tunner: { run: typeof run; ack: () => void; watch: () => void; aim: typeof aim; check: (x: number, y: number) => void } | undefined;
}

const flow = globalThis.__tunnerFlow ?? -1;
const send = globalThis.__tunnerSend;
const errors: Array<string> = [];
let acknowledge: (() => void) | undefined;
let leaving = false;
let watching = false;
let lastTarget: Box | undefined;

function post(message: Message): void {
  send?.(JSON.stringify({ flow, ...message }));
}

/** An error in the page fails a played flow, so a person recording one hears of it at once. */
function fault(text: string): void {
  errors.push(text);
  if (watching) {
    post({ recorded: { notice: `The page reported an error: ${text.slice(0, 200)}` } });
  }
}

/** Post a message and wait until the runner has dealt with it. */
async function ask(message: Message): Promise<void> {
  await new Promise<void>((resolve) => {
    acknowledge = resolve;
    post(message);
  });
}

/** Ask the runner for a trusted browser input event and wait until it was delivered. */
async function realInput(input: NonNullable<Message['input']>): Promise<void> {
  await ask({ input });
}

function entries(arg: Json): Array<[string, Json]> {
  if (typeof arg !== 'object' || arg === null || Array.isArray(arg)) {
    throw new Error('this action needs a map, such as: { field "Name": "Apollo" }');
  }
  return Object.entries(arg);
}

const strings = (arg: Json): Array<string> => (Array.isArray(arg) ? arg.map(String) : [String(arg)]);

async function target(locator: string): Promise<Element> {
  let found: Array<Element> = [];
  const problem = await until(() => {
    found = find(locator);
    const [element] = found;
    if (element === undefined) {
      return `cannot find ${locator}; ${describeMissing(locator)}`;
    }
    if (found.length > 1) {
      return `${locator} matches ${found.length} elements; narrow it with a parent`;
    }
    return element.matches(':disabled') ? `${locator} is disabled` : undefined;
  });
  if (problem !== undefined) {
    throw new Error(problem);
  }
  const [element] = found;
  if (element === undefined) {
    throw new Error(`${locator} disappeared`);
  }
  // Scroll only when needed, so pictures of a played flow do not jump around.
  element.scrollIntoView({ block: 'nearest', behavior: 'instant' });
  const box = element.getBoundingClientRect();
  lastTarget = [box.left / innerWidth, box.top / innerHeight, box.width / innerWidth, box.height / innerHeight];
  return element;
}

/** The point a user would click, or an error naming whatever covers it. */
function clickPoint(element: Element, locator: string): { x: number; y: number } {
  const box = element.getBoundingClientRect();
  const x = box.left + box.width / 2;
  const y = box.top + box.height / 2;
  const hit = document.elementFromPoint(x, y);
  const label = hit?.closest('label');
  if (hit === null || !(element.contains(hit) || label?.control === element)) {
    const cover = hit === null ? 'it is off screen' : `<${hit.tagName.toLowerCase()} class="${hit.className}"> covers it`;
    throw new Error(`cannot click ${locator}: ${cover}`);
  }
  return { x, y };
}

async function click(locator: string, trusted: boolean): Promise<void> {
  const element = await target(locator);
  const point = clickPoint(element, locator);
  if (trusted) {
    await realInput({ click: point });
    return;
  }
  const init = { bubbles: true, cancelable: true, composed: true, clientX: point.x, clientY: point.y, view: globalThis.window };
  element.dispatchEvent(new PointerEvent('pointerdown', { ...init, isPrimary: true }));
  if (element.dispatchEvent(new MouseEvent('mousedown', init))) {
    const focusable = element.closest('a[href],button,input,select,textarea,[tabindex]');
    if (isHtml(focusable)) {
      focusable.focus({ preventScroll: true });
    } else if (isHtml(document.activeElement)) {
      document.activeElement.blur();
    }
  }
  element.dispatchEvent(new PointerEvent('pointerup', { ...init, isPrimary: true }));
  element.dispatchEvent(new MouseEvent('mouseup', init));
  if (isHtml(element)) {
    element.click();
  } else {
    element.dispatchEvent(new MouseEvent('click', init));
  }
}

async function fill(locator: string, value: string, trusted: boolean): Promise<void> {
  const element = await target(locator);
  if (!(isInput(element) || isTextArea(element))) {
    throw new TypeError(`${locator} is not a text field`);
  }
  if (element.readOnly) {
    throw new Error(`${locator} is read-only`);
  }
  element.focus();
  if (trusted && value !== '') {
    element.select();
    await realInput({ text: value });
    return;
  }
  const prototype = isInput(element) ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
  // React tracks the value property, so go through the native setter as real typing does.
  Reflect.set(prototype, 'value', value, element);
  element.dispatchEvent(new InputEvent('input', { bubbles: true, data: value, inputType: 'insertText' }));
  element.dispatchEvent(new Event('change', { bubbles: true }));
}

async function select(locator: string, label: string): Promise<void> {
  const element = await target(locator);
  if (!(isSelect(element))) {
    throw new TypeError(`${locator} is not a select`);
  }
  const option = [...element.options].find((o) => o.label === label);
  if (option === undefined || option.disabled) {
    throw new Error(`${locator} has no enabled option "${label}"; it has ${[...element.options].map((o) => o.label).join(', ')}`);
  }
  choose(element, option);
}

function valueOf(locator: string): string | undefined {
  const [element] = find(locator);
  if (isInput(element) && element.type === 'checkbox') {
    return element.checked ? 'checked' : 'unchecked';
  }
  const holder = isInput(element) || isTextArea(element) || isSelect(element);
  return holder ? element.value : undefined;
}

async function expectAll(checks: Array<[string, () => string | undefined]>): Promise<void> {
  for (const [, check] of checks) {
    const problem = await until(check);
    if (problem !== undefined) {
      throw new Error(problem);
    }
  }
}

async function checkDatabase(sql: string, expected: Json): Promise<void> {
  const response = await realFetch('/__tunner/sql', { method: 'POST', body: sql });
  const rows: unknown = await response.json();
  if (!Array.isArray(rows)) {
    throw new TypeError(`${sql}: ${isRecord(rows) ? String(rows.error) : 'no answer'}`);
  }
  const first: unknown = rows[0];
  const actual = isRecord(first) ? (Object.values(first)[0] ?? null) : null;
  if (actual !== expected) {
    throw new Error(`database: ${sql} gave ${JSON.stringify(actual)}, expected ${JSON.stringify(expected)}`);
  }
}

async function perform(step: Step, trusted: boolean): Promise<void> {
  const { arg } = step;
  switch (step.do) {
    case 'open': {
      leaving = true;
      location.assign(String(arg));
      break;
    }
    case 'click': {
      await click(String(arg), trusted);
      break;
    }
    case 'fill': {
      for (const [locator, value] of entries(arg)) {
        await fill(locator, String(value), trusted);
      }
      break;
    }
    case 'select': {
      for (const [locator, value] of entries(arg)) {
        await select(locator, String(value));
      }
      break;
    }
    case 'press': {
      await realInput({ key: String(arg) });
      break;
    }
    case 'see': {
      await expectAll(strings(arg).map((l) => [l, () => (find(l).length > 0 ? undefined : `cannot see ${l}; ${describeMissing(l)}`)]));
      break;
    }
    case 'not_see': {
      // The page has settled already, so an element that is absent now is really absent.
      for (const locator of strings(arg)) {
        if (find(locator).length > 0) {
          throw new Error(`${locator} should not be visible`);
        }
      }
      break;
    }
    case 'value': {
      await expectAll(
        entries(arg).map(([l, expected]) => [l, () => {
          const actual = valueOf(l);
          return actual === String(expected) ? undefined : `${l} is ${JSON.stringify(actual)}, expected ${JSON.stringify(expected)}`;
        }]),
      );
      break;
    }
    case 'db': {
      for (const [sql, expected] of entries(arg)) {
        await checkDatabase(sql, expected);
      }
      break;
    }
    default: {
      throw new Error(`unknown action ${String(step.do satisfies never)}`);
    }
  }
}

async function finish(result: Message): Promise<void> {
  seal();
  localStorage.clear();
  sessionStorage.clear();
  const databases = await indexedDB.databases();
  for (const { name } of databases) {
    if (name !== undefined) {
      indexedDB.deleteDatabase(name);
    }
  }
  post(result);
}

/** Run steps from `from`. `acted` means step `from` already ran and caused this page load. */
async function run(steps: Array<Step>, from: number, acted: boolean, trusted: boolean, capture: boolean): Promise<void> {
  for (const [index, step] of steps.entries()) {
    if (index < from) {
      continue;
    }
    const started = startReal();
    lastTarget = undefined;
    try {
      if (index > from || !acted) {
        post({ acting: index });
        await perform(step, trusted);
      }
      if (leaving) {
        return;
      }
      await settle(500);
      if (leaving) {
        return;
      }
      if (errors.length > 0) {
        throw new Error(`page error: ${errors.join('; ')}`);
      }
      const report = { step: index, outline: outline(), ms: elapsedReal(started), target: lastTarget, issues: issues() };
      if (capture) {
        await ask(report);
      } else {
        post(report);
      }
    } catch (error) {
      const text = error instanceof Error ? error.message : String(error);
      await finish({ failed: index, error: text, outline: outline(), target: lastTarget });
      return;
    }
  }
  await finish({ done: true });
}

if (send !== undefined) {
  install();
  globalThis.window.addEventListener('error', (event) => {
    fault(event.message);
  });
  globalThis.window.addEventListener('unhandledrejection', (event) => {
    fault(String(event.reason));
  });
  const report = console.error.bind(console);
  console.error = (...args: Array<unknown>) => {
    fault(args.map(String).join(' ').slice(0, 300));
    report(...args);
  };
  globalThis.alert = () => undefined;
  globalThis.confirm = () => true;
  navigation.addEventListener('navigate', (event) => {
    if (!event.destination.sameDocument && event.downloadRequest === null) {
      leaving = true;
      queueMicrotask(() => {
        // A router may cancel or intercept the navigation, in which case this page stays.
        if (event.defaultPrevented || navigation.transition !== null) {
          leaving = false;
        }
      });
    }
  });
  globalThis.__tunner = {
    run,
    ack: () => {
      acknowledge?.();
    },
    watch: () => {
      watching = true;
      for (const text of errors.splice(0)) {
        fault(text);
      }
      live();
      watch((recorded) => {
        post({ recorded });
      });
    },
    aim,
    check: (x, y) => {
      const recorded = check(x, y);
      post({ recorded: recorded ?? { notice: 'There is nothing there to check. Click a word, a button or a field.' } });
    },
  };
  post({ boot: true });
}
