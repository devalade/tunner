/** Element checks by tag, which also hold for elements that come from another document. */
export type Json = string | number | boolean | null | Array<Json> | { [key: string]: Json };

export const isInput = (e: Element | null | undefined): e is HTMLInputElement => e?.tagName === 'INPUT';
export const isTextArea = (e: Element | null | undefined): e is HTMLTextAreaElement => e?.tagName === 'TEXTAREA';
export const isSelect = (e: Element | null | undefined): e is HTMLSelectElement => e?.tagName === 'SELECT';
export const isHtml = (e: Element | null | undefined): e is HTMLElement => e?.namespaceURI === 'http://www.w3.org/1999/xhtml';
export const isElement = (node: Node): node is Element => node.nodeType === Node.ELEMENT_NODE;
export const isText = (node: Node): node is Text => node.nodeType === Node.TEXT_NODE;

/** Anything a JSON parser returned. */
export const isJson = (value: unknown): value is Json => value !== undefined;
export const isRecord = (value: unknown): value is { [key: string]: Json } => typeof value === 'object' && value !== null && !Array.isArray(value);

export function isButton(element: Element): element is HTMLButtonElement {
  return element.tagName === 'BUTTON';
}
