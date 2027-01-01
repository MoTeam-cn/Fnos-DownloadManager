// Run with: node scripts/test-local-files.mjs (from web/). Uses Node 24 native TypeScript stripping.
import assert from 'node:assert/strict';
import { formatLocalFilesExport, localFilesExportName, LOCAL_FILES_HEADER } from '../src/utils/localFiles.ts';

let passed = 0;
function check(label, fn) { fn(); passed += 1; console.log('PASS ' + label); }

const sample = {
  checkedAt: '2027-01-01T10:00:00Z',
  root: '/vol1/1000/Common/美味',
  files: [
    { name: 'a.mp4', path: '/vol1/1000/Common/美味/女优A/a.mp4', size: 123 },
    { name: 'b.mp4 LTX', path: '/vol1/1000/Common/美味/女优B/b.mp4 LTX', size: 456 },
  ],
  total: 2,
  truncated: false,
  skipped: { hidden: 1, system: 2, symlink: 0, unreadable: 0, depth: 0 },
};
const at = new Date('2027-01-01T18:30:45+08:00');

check('starts with local files header', () => {
  const text = formatLocalFilesExport(sample, at);
  assert.equal(text.split('\n')[0], LOCAL_FILES_HEADER);
  assert.equal(LOCAL_FILES_HEADER, '# MODL-LOCAL-FILES-V1');
});
check('header carries export time, root and count', () => {
  const lines = formatLocalFilesExport(sample, at).split('\n');
  assert.ok(lines.includes('# exportedAt: 2027-01-01T10:30:45.000Z'), lines.slice(0, 6).join(' | '));
  assert.ok(lines.includes('# root: /vol1/1000/Common/美味'));
  assert.ok(lines.includes('# files: 2'));
});
check('skipped counts are recorded only when non-zero', () => {
  const text = formatLocalFilesExport(sample, at);
  assert.ok(text.includes('# skipped: hidden=1 system=2 symlink=0 unreadable=0 depth=0'));
  const clean = formatLocalFilesExport({ ...sample, skipped: { hidden: 0, system: 0, symlink: 0, unreadable: 0, depth: 0 } }, at);
  assert.ok(!clean.includes('# skipped:'));
});
check('one JSON object per file with names preserved verbatim', () => {
  const rows = formatLocalFilesExport(sample, at).split('\n').filter((line) => line.startsWith('{'));
  assert.equal(rows.length, 2);
  assert.deepEqual(JSON.parse(rows[0]), sample.files[0]);
  assert.deepEqual(JSON.parse(rows[1]), sample.files[1]);
  assert.equal(JSON.parse(rows[1]).name, 'b.mp4 LTX');
});
check('truncated scan is flagged', () => {
  const text = formatLocalFilesExport({ ...sample, truncated: true }, at);
  assert.ok(text.includes('# truncated: true'));
  assert.ok(!formatLocalFilesExport(sample, at).includes('# truncated:'));
});
check('empty file list still carries count zero', () => {
  const text = formatLocalFilesExport({ ...sample, files: [], total: 0 }, at);
  assert.ok(text.includes('# files: 0'));
  assert.equal(text.split('\n').filter((line) => line.startsWith('{')).length, 0);
});
check('export filename uses local timestamp', () => {
  assert.equal(localFilesExportName(at), 'modl-local-files-20270101-183045.txt');
  assert.equal(localFilesExportName(new Date(2027, 0, 2, 3, 4, 5)), 'modl-local-files-20270102-030405.txt');
});

console.log(passed + ' tests passed');
