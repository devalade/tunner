/**
 * The same cases through Playwright, for a speed comparison. Start `tunner serve demo` first.
 * Usage: bun bench/playwright.ts [every nth case]
 */
import { chromium } from 'playwright';
import type { Locator, Page } from 'playwright';

type Json = string | number | boolean | null | Array<Json> | { [key: string]: Json };
type Role = Parameters<Page['getByRole']>[0];
interface Step { do: string; arg: Json }
interface Case { serial: number; id: string; start: string; steps: Array<Step> }

const WORKERS = navigator.hardwareConcurrency;
const FIELDS = 'input:not([type=checkbox]), textarea, select';

const isCases = (value: unknown): value is Array<Case> => Array.isArray(value) && value.length > 0;

/** Flows only use ARIA role names here; `text` and `field` are handled before this. */
const isRole = (role: string): role is Role => role !== 'text' && role !== 'field';

function locate(page: Page, locator: string): Locator {
  let scope: Locator = page.locator('html');
  for (const part of locator.matchAll(/(?<role>[a-z]+)(?:\s+"(?<name>[^"]*)")?\s*(?:>\s*|$)/gu)) {
    const { role = '', name } = part.groups ?? {};
    if (role === 'text') {
      scope = scope.getByText(name ?? '');
    } else if (role === 'field') {
      scope = scope.getByLabel(name ?? '', { exact: true }).and(page.locator(FIELDS));
    } else if (!isRole(role)) {
      throw new Error(`unknown role ${role}`);
    } else if (['row', 'alert', 'article'].includes(role)) {
      scope = scope.getByRole(role).filter({ hasText: name ?? '' }).or(scope.getByRole(role, { name: name ?? '' }));
    } else {
      scope = scope.getByRole(role, name === undefined ? {} : { name, exact: true });
    }
  }
  return scope;
}

async function perform(page: Page, step: Step, origin: string): Promise<void> {
  const list = (Array.isArray(step.arg) ? step.arg : [step.arg]).map(String);
  const pairs = typeof step.arg === 'object' && step.arg !== null ? Object.entries(step.arg) : [];
  switch (step.do) {
    case 'open': { await page.goto(origin + list[0]); break; }
    case 'click': { await locate(page, list[0] ?? '').click(); break; }
    case 'press': { await page.keyboard.press(list[0] ?? ''); break; }
    case 'fill': { for (const [l, v] of pairs) { await locate(page, l).fill(String(v)); } break; }
    case 'select': { for (const [l, v] of pairs) { await locate(page, l).selectOption({ label: String(v) }); } break; }
    case 'see': { for (const l of list) { await locate(page, l).first().waitFor(); } break; }
    case 'not_see': { for (const l of list) { await locate(page, l).first().waitFor({ state: 'hidden' }); } break; }
    case 'value': {
      for (const [l, v] of pairs) {
        const deadline = Date.now() + 5000;
        while ((await locate(page, l).inputValue()) !== String(v)) {
          if (Date.now() > deadline) { throw new Error(`${l} is not ${String(v)}`); }
          await page.waitForTimeout(20);
        }
      }
      break;
    }
    case 'db': {
      for (const [sql, expected] of pairs) {
        const response = await page.request.post(`${origin}/__tunner/sql`, { data: sql });
        const rows: unknown = await response.json();
        const row: unknown = Array.isArray(rows) ? rows[0] : undefined;
        if (typeof row !== 'object' || row === null || Object.values(row)[0] !== expected) { throw new Error(`${sql} did not give ${String(expected)}`); }
      }
      break;
    }
    default: { throw new Error(`unknown step ${step.do}`); }
  }
}

const every = Number(process.argv[2] ?? 1);
const all: unknown = await Bun.file(`${import.meta.dir}/../.tunner/cases.json`).json();
if (!isCases(all)) {
  throw new Error('start `tunner serve demo` first');
}
const cases = all.filter((_, i) => i % every === 0);
const browsers = await Promise.all(Array.from({ length: Math.ceil(WORKERS / 4) }, async () => await chromium.launch()));
const started = performance.now();
let next = 0;
let failed = 0;
await Promise.all(Array.from({ length: WORKERS }, async (_, worker) => {
  for (let test = cases[next++]; test !== undefined; test = cases[next++]) {
    const context = await (browsers[worker % browsers.length] ?? browsers[0])?.newContext({ viewport: { width: 1280, height: 800 } });
    const page = await context?.newPage();
    if (page === undefined) { throw new Error('no page'); }
    page.setDefaultTimeout(8000);
    try {
      for (const step of test.steps) { await perform(page, step, `http://c${test.serial}.localhost:4477`); }
    } catch (error) {
      failed += 1;
      if (failed <= 5) { process.stdout.write(`${test.id}: ${String(error).slice(0, 300)}\n`); }
    }
    await context?.close();
  }
}));
const seconds = (performance.now() - started) / 1000;
process.stdout.write(`Playwright: ${cases.length} cases, ${failed} failed, ${seconds.toFixed(1)} s with ${WORKERS} workers\n`);
await Promise.all(browsers.map(async (b) => { await b.close(); }));
