/** Element checks by tag, which also hold for elements that come from another document. */
export type Json = string | number | boolean | null | Array<Json> | { [key: string]: Json };

export const isInput = (e: Element | null | undefined): e is HTMLInputElement => e?.tagName === 'INPUT';
export const isTextArea = (e: Element | null | undefined): e is HTMLTextAreaElement => e?.tagName === 'TEXTAREA';
export const isSelect = (e: Element | null | undefined): e is HTMLSelectElement => e?.tagName === 'SELECT';
export const isHtml = (e: Element | null | undefined): e is HTMLElement => e?.namespaceURI === 'http://www.w3.org/1999/xhtml';
export const isElement = (node: Node): node is Element => node.nodeType === Node.ELEMENT_NODE;
export const isLabel = (e: Element): e is HTMLLabelElement => e.tagName === 'LABEL';
export const isNode = (value: unknown): value is Node => typeof value === 'object' && value !== null && 'nodeType' in value;
export const isText = (node: Node): node is Text => node.nodeType === Node.TEXT_NODE;

/** Anything a JSON parser returned. */
export const isJson = (value: unknown): value is Json => value !== undefined;
export const isRecord = (value: unknown): value is { [key: string]: Json } => typeof value === 'object' && value !== null && !Array.isArray(value);

export function isButton(element: Element): element is HTMLButtonElement {
  return element.tagName === 'BUTTON';
}

/** Pick an option the way a person does: React hears it as a real change. */
export function choose(element: HTMLSelectElement, option: HTMLOptionElement): void {
  element.focus();
  Reflect.set(HTMLSelectElement.prototype, 'value', option.value, element);
  element.dispatchEvent(new Event('input', { bubbles: true }));
  element.dispatchEvent(new Event('change', { bubbles: true }));
}
