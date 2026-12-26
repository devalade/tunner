/** Breaks the demo app on purpose, one bug at a time, and checks that Tunner notices each one. */
import { cp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { availableParallelism } from 'node:os';
import { resolve } from 'node:path';

interface Mutant { name: string; file: string; from: string; to: string }
interface Report { failed: number; changed: number }

const isReport = (value: unknown): value is Report => typeof value === 'object' && value !== null && 'failed' in value && 'changed' in value;

const MUTANTS: Array<Mutant> = [
  { name: 'viewers can edit projects', file: 'projects.tsx', from: "const canEdit = me.role !== 'viewer';", to: 'const canEdit = true;' },
  { name: 'members can delete projects', file: 'projects.tsx', from: "const canDelete = me.role === 'owner' || me.role === 'admin';", to: "const canDelete = me.role !== 'viewer';" },
  { name: 'free plan limit is off by one', file: 'projects.tsx', from: 'data.length >= FREE_LIMIT', to: 'data.length > FREE_LIMIT' },
  { name: 'search is case-sensitive', file: 'projects.tsx', from: 'p.name.toLowerCase().includes(search.toLowerCase())', to: 'p.name.includes(search)' },
  { name: 'pages overlap by one row', file: 'projects.tsx', from: 'found.slice(page * PAGE,', to: 'found.slice(page * PAGE - page,' },
  { name: 'filter keeps the old page', file: 'projects.tsx', from: 'setStatus(e.target.value); setPage(0);', to: 'setStatus(e.target.value);' },
  { name: 'delete never reaches the server', file: 'projects.tsx', from: "await send('DELETE', `projects/${project.id}`);", to: '' },
  { name: 'no confirmation message', file: 'main.tsx', from: 'setToast(text);', to: '' },
  { name: 'members see email addresses', file: 'pages.tsx', from: '{manage ? <td>{member.email}</td> : undefined}', to: '<td>{member.email}</td>' },
  { name: 'chat drops split chunks', file: 'pages.tsx', from: 'answer += delta;', to: 'answer = delta;' },
  { name: 'Escape does not close dialogs', file: 'parts.tsx', from: "event.key === 'Escape'", to: "event.key === 'Esc'" },
  { name: 'invisible layer covers the page', file: 'style.css', from: '.shell { display: grid;', to: '.shell::after { content: ""; position: fixed; inset: 0; } .shell { display: grid;' },
  { name: 'typo in text no flow mentions', file: 'pages.tsx', from: 'Ask an admin to invite people.', to: 'Ask an admin to invte people.' },
];

const root = resolve(import.meta.dir, '..');
/** A few at a time: each run already uses half of the processors. */
const LANES = 3;

async function caught(mutant: Mutant, index: number): Promise<boolean> {
  const dir = `${root}/.tunner/mutants/${index}`;
  await rm(dir, { recursive: true, force: true });
  await mkdir(`${dir}/dist`, { recursive: true });
  await cp(`${root}/demo/app`, `${dir}/app`, { recursive: true });
  const path = `${dir}/app/${mutant.file}`;
  const source = await readFile(path, 'utf8');
  if (!source.includes(mutant.from)) {
    throw new Error(`"${mutant.name}" no longer matches ${mutant.file}`);
  }
  await writeFile(path, source.replace(mutant.from, () => mutant.to));
  await Bun.build({ entrypoints: [`${dir}/app/main.tsx`], outdir: `${dir}/dist`, minify: true, define: { 'process.env.NODE_ENV': '"production"' } });
  await cp(`${dir}/app/index.html`, `${dir}/dist/index.html`);
  await cp(`${dir}/app/style.css`, `${dir}/dist/style.css`);
  // The report is written to the working folder, so each run has its own.
  const workers = String(Math.max(2, Math.floor(availableParallelism() / 2)));
  const run = Bun.spawn([`${root}/target/release/tunner`, 'run', `${root}/demo`, '--workers', workers], {
    cwd: dir, env: { ...process.env, TUNNER_DIST: `${dir}/dist` }, stdout: 'ignore', stderr: 'pipe',
  });
  if ((await run.exited) === 2) {
    throw new Error(await new Response(run.stderr).text());
  }
  const report: unknown = await Bun.file(`${dir}/.tunner/report.json`).json();
  if (!isReport(report)) {
    throw new Error('unreadable report');
  }
  const found = report.failed + report.changed > 0;
  process.stdout.write(`${found ? 'caught' : 'MISSED'}  ${mutant.name}: ${report.failed} failed, ${report.changed} changed screens\n`);
  return found;
}

let missed = 0;
const queue = [...MUTANTS.entries()];
async function lane(): Promise<void> {
  for (let next = queue.shift(); next !== undefined; next = queue.shift()) {
    const [index, mutant] = next;
    missed += (await caught(mutant, index)) ? 0 : 1;
  }
}
await Promise.all(Array.from({ length: LANES }, lane));
process.stdout.write(`${MUTANTS.length - missed} of ${MUTANTS.length} caught\n`);
process.exitCode = missed === 0 ? 0 : 1;
