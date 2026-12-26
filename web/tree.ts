/** Finds elements by role and name, and prints the screen as a readable outline. */
import { isButton, isElement, isInput, isSelect, isText, isTextArea } from './dom';

const TAG_ROLES: Record<string, string> = {
  A: 'link', ARTICLE: 'article', ASIDE: 'complementary', BUTTON: 'button', DIALOG: 'dialog',
  FORM: 'form', H1: 'heading', H2: 'heading', H3: 'heading', H4: 'heading', IMG: 'img',
  LI: 'listitem', MAIN: 'main', NAV: 'navigation', OL: 'list', OPTION: 'option',
  PROGRESS: 'progressbar', SELECT: 'combobox', TABLE: 'table', TD: 'cell', TEXTAREA: 'textbox',
  TH: 'columnheader', TR: 'row', UL: 'list',
};
const INPUT_ROLES: Record<string, string> = {
  checkbox: 'checkbox', radio: 'radio', range: 'slider', number: 'spinbutton', search: 'searchbox',
  button: 'button', submit: 'button', reset: 'button', hidden: '',
};
const FIELDS = new Set(['textbox', 'searchbox', 'combobox', 'spinbutton']);
const NAMED_BY_CONTENT = new Set([
  'button', 'link', 'heading', 'cell', 'columnheader', 'option', 'row', 'listitem', 'tab',
  'menuitem', 'alert', 'status', 'log', 'article', 'checkbox', 'radio', 'switch',
]);
/** Containers match on part of their text; controls must match exactly. */
const PARTIAL = new Set(['row', 'listitem', 'article', 'alert', 'status', 'log', 'cell']);
const LEAVES = new Set(['button', 'link', 'heading', 'option', 'tab', 'menuitem', 'columnheader']);

export const clean = (text: string | null | undefined): string => (text ?? '').replaceAll(/\s+/gu, ' ').trim();

export function roleOf(element: Element): string {
  const explicit = element.getAttribute('role');
  if (explicit !== null) {
    return explicit;
  }
  if (isInput(element)) {
    return INPUT_ROLES[element.type] ?? 'textbox';
  }
  return TAG_ROLES[element.tagName] ?? '';
}

function nameOf(element: Element, role: string): string {
  const ids = element.getAttribute('aria-labelledby');
  if (ids !== null) {
    return clean(ids.split(' ').map((id) => document.querySelector(`#${CSS.escape(id)}`)?.textContent).join(' '));
  }
  const label = clean(element.getAttribute('aria-label'));
  if (label !== '') {
    return label;
  }
  if (isInput(element) || isSelect(element) || isTextArea(element)) {
    const labels = clean([...(element.labels ?? [])].map((l) => l.textContent).join(' '));
    return labels === '' ? clean(element.getAttribute('placeholder') ?? element.title) : labels;
  }
  // A <label> also names a button, which is how many checkbox and switch components are built.
  if (isButton(element) && element.labels.length > 0) {
    const labels = clean([...element.labels].map((l) => l.textContent).join(' '));
    if (labels !== '') {
      return labels;
    }
  }
  const text = NAMED_BY_CONTENT.has(role) ? clean(element.textContent) : '';
  return text === '' ? clean(element.getAttribute('alt') ?? element.getAttribute('title')) : text;
}

export function visible(element: Element): boolean {
  return element.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && element.closest('[aria-hidden="true"]') === null;
}

/** The name without the marks that forms add to a label. */
const plainName = (element: Element, role: string): string => nameOf(element, role).replace(/\s*(?:\*|optional|\(optional\))$/iu, '');

interface Part { role: string; name: string | undefined }

function unquote(quoted: string): string {
  const text: unknown = JSON.parse(quoted);
  return clean(String(text));
}

export function parse(locator: string): Array<Part> {
  const parts = [...locator.matchAll(/(?<role>[a-z]+)(?:\s+(?<name>"(?:[^"\\]|\\.)*"))?\s*(?:>\s*|$)/gu)];
  if (parts.length === 0 || parts.map((p) => p[0]).join('') !== locator) {
    throw new Error(`cannot read \`${locator}\`; write it as: button "Save", or row "Apollo" > button "Delete"`);
  }
  return parts.map((part) => {
    const name = part.groups?.name;
    return { role: part.groups?.role ?? '', name: name === undefined ? undefined : unquote(name) };
  });
}

function matching(root: ParentNode, { role, name }: Part): Array<Element> {
  const all = [...root.querySelectorAll('*')];
  if (role === 'text') {
    const holds = all.filter((e) => e.tagName !== 'SCRIPT' && e.tagName !== 'STYLE' && clean(e.textContent).includes(name ?? ''));
    const deepest = holds.filter((e) => !holds.some((other) => other !== e && e.contains(other)));
    return deepest.filter((element) => visible(element));
  }
  return all.filter((element) => {
    const actual = roleOf(element);
    if (role === 'field' ? !FIELDS.has(actual) : actual !== role) {
      return false;
    }
    if (name !== undefined) {
      const text = plainName(element, actual);
      if (PARTIAL.has(role) ? !text.includes(name) : text !== name) {
        return false;
      }
    }
    return visible(element);
  });
}

export function find(locator: string): Array<Element> {
  let found: Array<Element> = [document.documentElement];
  for (const part of parse(locator)) {
    found = [...new Set(found.flatMap((root) => matching(root, part)))];
  }
  return found;
}

const SCOPES = new Set([
  'dialog', 'alertdialog', 'row', 'listitem', 'article', 'form', 'navigation', 'main', 'list',
  'table', 'region', 'tabpanel', 'complementary', 'group', 'menu', 'listbox',
]);

/** Short texts inside a container that could tell it apart from its neighbours. */
function marks(container: Element, except: Element): Array<string> {
  const texts = new Set<string>();
  for (const e of container.querySelectorAll('*')) {
    const text = e.childElementCount === 0 && !except.contains(e) && visible(e) ? clean(e.textContent) : '';
    if (text.length > 1 && text.length <= 60) {
      texts.add(text);
    }
  }
  return [...texts].slice(0, 6);
}

function ways(element: Element, inside: Element): Array<string> {
  const role = roleOf(element);
  if (!/^[a-z]+$/u.test(role)) {
    return [];
  }
  if (PARTIAL.has(role)) {
    return marks(element, inside).map((text) => `${role} ${JSON.stringify(text)}`);
  }
  const name = plainName(element, role);
  const roles = FIELDS.has(role) ? ['field', role] : [role];
  return name === '' || name.length > 120 ? roles : roles.map((r) => `${r} ${JSON.stringify(name)}`);
}

/** The shortest locator that finds this element and nothing else. The opposite of `find`. */
export function locate(element: Element): string | undefined {
  const only = (locator: string): boolean => {
    const found = find(locator);
    return found.length === 1 && found[0] === element;
  };
  const text = clean(element.textContent);
  const own = ways(element, element.ownerDocument.head);
  if (own.length === 0 && text !== '' && text.length <= 120) {
    own.push(`text ${JSON.stringify(text)}`);
  }
  // "Edit" in a table is only alone until the next row arrives, so say which row it is in.
  const row = roleOf(element) === 'button' ? element.closest('tr,li,article,[role="row"],[role="listitem"]') : null;
  const inRow = row === null ? [] : ways(row, element).flatMap((outer) => own.map((inner) => `${outer} > ${inner}`));
  const direct = [...inRow, ...own].find((way) => only(way));
  if (direct !== undefined) {
    return direct;
  }
  for (let parent = element.parentElement; parent !== null; parent = parent.parentElement) {
    if (SCOPES.has(roleOf(parent))) {
      const nested = ways(parent, element).flatMap((outer) => own.map((inner) => `${outer} > ${inner}`));
      const found = nested.find((way) => only(way));
      if (found !== undefined) {
        return found;
      }
    }
  }
  return undefined;
}

/** What is on screen instead, so a failure can be fixed without opening a browser. */
export function describeMissing(locator: string): string {
  const { role } = parse(locator).at(-1) ?? { role: 'text' };
  if (role === 'text') {
    return `on screen: ${clean(document.body.innerText).slice(0, 200)}`;
  }
  const names = matching(document, { role, name: undefined }).map((e) => `"${nameOf(e, roleOf(e)).slice(0, 40)}"`);
  return names.length === 0 ? `no visible ${role} on screen` : `visible ${role}s: ${names.slice(0, 8).join(', ')}`;
}

function states(element: Element): string {
  const out: Array<string> = [];
  if (element.matches(':disabled') || element.getAttribute('aria-disabled') === 'true') {
    out.push('disabled');
  }
  if (isInput(element) && (element.type === 'checkbox' || element.type === 'radio')) {
    out.push(element.checked ? 'checked' : 'unchecked');
  } else if (isInput(element) || isTextArea(element) || isSelect(element)) {
    out.push(`value=${JSON.stringify(element.value)}`);
  }
  if (roleOf(element) === 'combobox' && !isInput(element) && !isSelect(element)) {
    out.push(`text=${JSON.stringify(clean(element.textContent))}`);
  }
  for (const key of ['aria-checked', 'aria-pressed', 'aria-selected', 'aria-expanded', 'aria-current', 'aria-invalid', 'aria-busy']) {
    const value = element.getAttribute(key);
    if (value !== null && value !== 'false') {
      out.push(`${key.slice(5)}=${value}`);
    }
  }
  // Browsers take focus off a disabled control at the next paint, so it is not a stable fact.
  if (document.activeElement === element && !element.matches(':disabled')) {
    out.push('focused');
  }
  return out.length === 0 ? '' : ` [${out.join(' ')}]`;
}

export function outline(): string {
  const lines = [location.pathname + location.search];
  const walk = (node: Node, depth: number): void => {
    if (isText(node)) {
      const text = clean(node.data);
      if (text !== '') {
        lines.push(`${' '.repeat(depth)}${text}`);
      }
      return;
    }
    if (!isElement(node) || node.tagName === 'SCRIPT' || node.tagName === 'STYLE' || node.getAttribute('aria-hidden') === 'true') {
      return;
    }
    const displayed = getComputedStyle(node);
    if (displayed.display === 'none' || (displayed.display !== 'contents' && !visible(node))) {
      return;
    }
    const role = roleOf(node);
    const leaf = LEAVES.has(role) || FIELDS.has(role);
    if (role !== '') {
      const name = leaf || !NAMED_BY_CONTENT.has(role) || node.hasAttribute('aria-label') ? nameOf(node, role) : '';
      lines.push(`${' '.repeat(depth)}${role}${name === '' ? '' : ` "${name}"`}${states(node)}`);
    }
    if (!leaf) {
      for (const child of node.childNodes) {
        walk(child, role === '' ? depth : depth + 1);
      }
    }
  };
  walk(document.body, 1);
  return lines.join('\n');
}

const CONTROLS = new Set(['button', 'link', 'checkbox', 'radio', 'switch', 'slider', ...FIELDS]);

/** Mistakes no flow has to mention: they are wrong on any screen. */
export function issues(): Array<string> {
  const out = new Set<string>();
  const page = document.scrollingElement;
  if (page !== null && page.scrollWidth > innerWidth + 1) {
    const wide = [...document.body.querySelectorAll('*')].filter((e) => visible(e) && e.getBoundingClientRect().right > innerWidth + 1);
    const culprit = wide.find((e) => !wide.some((other) => other !== e && e.contains(other)));
    out.add(`the page is ${page.scrollWidth - innerWidth} px wider than the screen, near <${culprit?.tagName.toLowerCase() ?? '?'}> "${clean(culprit?.textContent).slice(0, 40)}"`);
  }
  for (const element of document.body.querySelectorAll('*')) {
    if (element.tagName === 'IMG' && 'naturalWidth' in element && 'complete' in element && element.complete === true && element.naturalWidth === 0 && visible(element)) {
      out.add(`broken image ${element.getAttribute('src')?.slice(0, 80) ?? ''}`);
    }
    const role = roleOf(element);
    if (CONTROLS.has(role) && visible(element) && nameOf(element, role) === '' && element.querySelector('img[alt]:not([alt=""]), svg[aria-label], svg title') === null) {
      out.add(`a ${role} has no name for screen readers: ${element.outerHTML.slice(0, 110)}`);
    }
  }
  return [...out];
}
