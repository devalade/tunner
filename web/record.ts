/** Watches a person use the page and says what they did as flow steps. */
import { realTimeout } from './clock';
import { choose, isElement, isHtml, isInput, isLabel, isNode, isSelect, isText, isTextArea } from './dom';
import type { Json } from './dom';
import { clean, locate, outline, roleOf } from './tree';

export type Box = [left: number, top: number, width: number, height: number];
/** A step, or something the person should know. `newline` means the last key was typed text. */
export type Recorded = { do: string; arg: Json; newline?: boolean } | { notice: string };
type Tell = (recorded: Recorded) => void;

const ACTS = new Set([
  'button', 'link', 'checkbox', 'radio', 'switch', 'tab', 'option', 'menuitem', 'menuitemcheckbox',
  'menuitemradio', 'combobox', 'slider', 'textbox', 'searchbox', 'spinbutton', 'treeitem',
]);
const KEYS = new Set(['Enter', 'Escape', 'Tab', 'Backspace', 'Space', 'ArrowLeft', 'ArrowUp', 'ArrowRight', 'ArrowDown']);
/** Keys that only edit or move the caret while typing. */
const EDITING = new Set(['Backspace', 'Space', 'ArrowLeft', 'ArrowUp', 'ArrowRight', 'ArrowDown']);
const TOGGLES = new Set(['checkbox', 'radio', 'button', 'submit', 'reset', 'file', 'image', 'color']);
const MENU = 'tunner-menu';

const elementAt = (event: Event): Element | undefined => {
  const [first] = event.composedPath();
  return isNode(first) && isElement(first) ? first : undefined;
};
const isField = (e: Element | null | undefined): e is HTMLInputElement | HTMLTextAreaElement =>
  isTextArea(e) || (isInput(e) && !TOGGLES.has(e.type));

/** The control a click lands on, going out from the innermost element. */
function control(target: Element): Element | undefined {
  for (let e: Element | null = target; e !== null; e = e.parentElement) {
    if (ACTS.has(roleOf(e)) || e.tagName === 'SUMMARY') {
      return e;
    }
    if (isLabel(e) && e.control !== null) {
      return e.control;
    }
  }
  return undefined;
}

/** A locator for what was clicked, or for the nearest thing around it that has one. */
function clickable(target: Element): string | undefined {
  const hit = control(target);
  const named = hit === undefined ? undefined : locate(hit);
  if (named !== undefined) {
    return named;
  }
  // Rows, cards and styled boxes: anything the page itself shows as clickable.
  for (let e: Element | null = target; e !== null && getComputedStyle(e).cursor === 'pointer'; e = e.parentElement) {
    const found = locate(e);
    if (found !== undefined) {
      return found;
    }
  }
  return hit === undefined ? undefined : locate(target);
}

/** Chrome draws the list of a <select> outside the page, where Tunner cannot show it. */
function openMenu(element: HTMLSelectElement, tell: Tell): void {
  document.querySelector(MENU)?.remove();
  const locator = locate(element);
  const box = element.getBoundingClientRect();
  const host = document.createElement(MENU);
  const list = document.createElement('div');
  const below = innerHeight - box.bottom;
  const up = below < 200 && box.top > below;
  list.style.cssText = `position:fixed;z-index:2147483647;left:${box.left}px;${up ? `bottom:${innerHeight - box.top + 4}px` : `top:${box.bottom + 4}px`};`
    + `min-width:${box.width}px;max-height:${Math.max(up ? box.top : below, 80) - 12}px;overflow:auto;box-sizing:border-box;padding:4px;`
    + 'background:#fff;color:#17181a;border:1px solid #d5d8dc;border-radius:8px;box-shadow:0 8px 24px #0003;font:14px system-ui';
  for (const option of element.options) {
    const item = document.createElement('div');
    item.textContent = option.label;
    item.style.cssText = `padding:6px 10px;border-radius:5px;cursor:default;white-space:nowrap;${option.disabled ? 'opacity:.4' : ''}${option.selected ? 'background:#eceef0' : ''}`;
    item.addEventListener('pointerup', () => {
      if (!option.disabled) {
        host.remove();
        choose(element, option);
        tell(locator === undefined ? { notice: 'That list has no name, so Tunner cannot record it.' } : { do: 'select', arg: { [locator]: option.label } });
      }
    });
    list.append(item);
  }
  host.attachShadow({ mode: 'open' }).append(list);
  document.documentElement.append(host);
}

/** What the page shows, whatever has the focus. */
const look = (): string => outline().replaceAll(/ ?\bfocused\b/gu, '');

/** Hear what a person does before the page does. */
function on<K extends keyof WindowEventMap>(type: K, handle: (event: WindowEventMap[K], target: Element) => void): void {
  globalThis.window.addEventListener(type, (event) => {
    const target = elementAt(event);
    if (event.isTrusted && target !== undefined && target.getRootNode() === document) {
      handle(event, target);
    }
  }, { capture: true });
}

export function watch(tell: Tell): void {
  let pressed: { locator: string | undefined; known: boolean; x: number; y: number } | undefined;

  /** Say `notice` if the page looks different shortly after. */
  const doubt = (notice: string): void => {
    const before = look();
    realTimeout(() => {
      if (look() !== before) {
        tell({ notice });
      }
    }, 400);
  };
  on('mousedown', (event, target) => {
    if (isSelect(target) && !target.disabled) {
      event.preventDefault();
      openMenu(target, tell);
    }
  });
  // Name the target before the page reacts, because the reaction may remove it.
  on('pointerdown', (event, target) => {
    document.querySelector(MENU)?.remove();
    const hit = control(target);
    pressed = isSelect(hit) || hit?.matches(':disabled') === true
      ? undefined
      : { locator: clickable(target), known: hit !== undefined, x: event.clientX, y: event.clientY };
  });
  on('pointerup', (event, target) => {
    const press = pressed;
    pressed = undefined;
    if (press === undefined) {
      return;
    }
    if (Math.hypot(event.clientX - press.x, event.clientY - press.y) > 6) {
      if (!isField(target)) {
        doubt('Dragging is not recorded, and it changed the page. This flow will not play back the same way.');
      }
    } else if (press.locator !== undefined) {
      tell({ do: 'click', arg: press.locator });
    } else if (press.known) {
      tell({ notice: 'That click was not recorded: what you clicked has no name that sets it apart.' });
    } else {
      doubt('That click changed the page, but Tunner cannot name what you clicked, so it is not recorded.');
    }
  });
  on('input', (event, target) => {
    if (isField(target)) {
      const locator = locate(target);
      if (locator === undefined) {
        tell({ notice: 'That field has no name that sets it apart, so typing in it is not recorded.' });
        return;
      }
      const newline = 'inputType' in event && event.inputType === 'insertLineBreak';
      tell({ do: 'fill', arg: { [locator]: target.value }, newline });
      if (isInput(target) && target.type === 'password') {
        tell({ notice: 'The password you typed will be readable in the flow file.' });
      }
    } else if (isInput(target) && target.type === 'file') {
      tell({ notice: 'Choosing files is not recorded yet.' });
    } else if (isHtml(target) && target.isContentEditable) {
      tell({ notice: 'Typing in this rich text editor is not recorded yet.' });
    }
  });
  on('change', (_, target) => {
    const locator = isSelect(target) ? locate(target) : undefined;
    if (isSelect(target) && locator !== undefined) {
      tell({ do: 'select', arg: { [locator]: target.selectedOptions[0]?.label ?? '' } });
    }
  });
  on('keydown', (event, target) => {
    const key = event.key === ' ' ? 'Space' : event.key;
    const typing = isField(target) || (isHtml(target) && target.isContentEditable);
    const steers = target.getAttribute('role') === 'combobox' || target.hasAttribute('aria-expanded') || target.hasAttribute('aria-activedescendant');
    if (isSelect(target) && key !== 'Tab' && key !== 'Escape') {
      return;
    }
    if (event.metaKey || event.ctrlKey || event.altKey || (event.shiftKey && KEYS.has(key))) {
      if (!typing || key === 'Tab') {
        doubt('That key combination changed the page, but Tunner cannot play it back yet.');
      }
    } else if (KEYS.has(key)) {
      if (!(typing && EDITING.has(key)) || (steers && key.startsWith('Arrow'))) {
        tell({ do: 'press', arg: key });
      }
    } else if (!typing && key !== 'Shift') {
      doubt(`Pressing ${key} changed the page, but Tunner cannot play that key back yet.`);
    }
  });
}

/** What a person means by pointing at a spot, as a step that checks it. */
function checkAt(x: number, y: number): { element: Element; step: Recorded } | undefined {
  const target = document.elementFromPoint(x, y);
  if (target === null) {
    return undefined;
  }
  const hit = control(target);
  if (hit !== undefined) {
    const locator = locate(hit);
    const holds = isInput(hit) && hit.type === 'checkbox' ? (hit.checked ? 'checked' : 'unchecked') : undefined;
    const value = holds ?? (isField(hit) || isSelect(hit) ? hit.value : undefined);
    if (locator !== undefined) {
      return { element: hit, step: value === undefined ? { do: 'see', arg: locator } : { do: 'value', arg: { [locator]: value } } };
    }
  }
  const heading = target.closest('h1,h2,h3,h4,[role="heading"],[role="alert"],[role="status"]');
  const element = heading ?? target;
  const text = clean(element.textContent);
  // Pointing at the empty part of a box means nothing in particular.
  const worded = heading !== null || [...element.childNodes].some((node) => isText(node) && clean(node.data) !== '');
  if (!worded || text === '' || text.length > 160) {
    return undefined;
  }
  return { element, step: { do: 'see', arg: (heading === null ? undefined : locate(heading)) ?? `text ${JSON.stringify(text)}` } };
}

/** Where the check would land, as fractions of the page. The runner reads the answer. */
export function aim(x: number, y: number): Box | null {
  const found = checkAt(x, y);
  if (found === undefined) {
    return null;
  }
  const box = found.element.getBoundingClientRect();
  return [box.left / innerWidth, box.top / innerHeight, box.width / innerWidth, box.height / innerHeight];
}

export function check(x: number, y: number): Recorded | undefined {
  return checkAt(x, y)?.step;
}
