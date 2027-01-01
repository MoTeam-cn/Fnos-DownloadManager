// Run with: node scripts/test-unfinished.mjs (from web/). Uses Node 24 native TypeScript stripping.
import assert from 'node:assert/strict';
import {
  collectFailedFiles,
  collectUnfinished,
  formatUnfinishedExport,
  unfinishedExportName,
} from '../src/utils/unfinished.ts';

let seq = 0;
function makeTask(overrides = {}) {
  seq += 1;
  return {
    gid: `gid-${seq}`,
    name: '',
    kind: 'http',
    status: 'active',
    totalBytes: 0,
    completedBytes: 0,
    downloadSpeed: 0,
    uploadSpeed: 0,
    etaSeconds: null,
    connections: 0,
    dir: '',
    errorCode: null,
    error: null,
    filesCount: 0,
    files: [],
    queuePosition: null,
    addedAt: null,
    uris: [],
    ...overrides,
  };
}

function makeFile(overrides = {}) {
  return { index: 0, path: '', name: '', length: 0, completedLength: 0, ...overrides };
}

let passed = 0;
function test(name, fn) {
  fn();
  passed += 1;
  console.log(`ok ${passed} - ${name}`);
}

test('excludes complete and removing tasks; counts considered tasks and statuses', () => {
  const complete = makeTask({
    status: 'complete',
    name: 'Complete',
    files: [makeFile({ name: 'c.bin', path: '/dl/c.bin', length: 10, completedLength: 10 })],
  });
  const removing = makeTask({
    status: 'removing',
    name: 'Removing',
    files: [makeFile({ name: 'r.bin', path: '/dl/r.bin', length: 10, completedLength: 5 })],
  });
  const active = makeTask({
    status: 'active',
    dir: '/dl',
    files: [makeFile({ name: 'a.bin', path: '/dl/a.bin', length: 100, completedLength: 10 })],
  });
  const waiting = makeTask({
    status: 'waiting',
    files: [makeFile({ name: 'w.bin', path: '/dl/w.bin', length: 200, completedLength: 0 })],
  });
  const paused = makeTask({
    status: 'paused',
    files: [makeFile({ name: 'p.bin', path: '/dl/p.bin', length: 300, completedLength: 100 })],
  });
  const error = makeTask({
    status: 'error',
    files: [makeFile({ name: 'e.bin', path: '/dl/e.bin', length: 400, completedLength: 0 })],
  });

  const res = collectUnfinished([complete, removing, active, waiting, paused, error]);
  assert.equal(res.taskCount, 4);
  assert.deepEqual(res.statusCounts, { active: 1, waiting: 1, paused: 1, error: 1 });
  assert.equal(res.skippedTasks, 0);
  assert.deepEqual(res.entries.map((e) => e.name), ['a.bin', 'w.bin', 'p.bin', 'e.bin']);
  assert.deepEqual(res.entries.map((e) => e.gid), [active.gid, waiting.gid, paused.gid, error.gid]);
  assert.ok(!res.entries.some((e) => e.gid === complete.gid || e.gid === removing.gid));
});

test('filters files: selected:false, fully downloaded and over-complete skipped; partial and length 0 included', () => {
  const t = makeTask({
    status: 'active',
    name: 'Mixed',
    dir: '/dl/mix',
    files: [
      makeFile({ name: 'unselected.bin', path: '/dl/mix/unselected.bin', length: 50, completedLength: 0, selected: false }),
      makeFile({ name: 'done.bin', path: '/dl/mix/done.bin', length: 100, completedLength: 100 }),
      makeFile({ name: 'partial.bin', path: '/dl/mix/partial.bin', length: 100, completedLength: 40 }),
      makeFile({ name: 'unknown.bin', path: '/dl/mix/unknown.bin', length: 0, completedLength: 0 }),
      makeFile({ name: 'over.bin', path: '/dl/mix/over.bin', length: 50, completedLength: 60 }),
      makeFile({ name: 'default-selected.bin', path: '/dl/mix/default-selected.bin', length: 30, completedLength: 10 }),
    ],
  });

  const res = collectUnfinished([t]);
  assert.deepEqual(
    res.entries.map((e) => ({ name: e.name, path: e.path, size: e.size })),
    [
      { name: 'partial.bin', path: '/dl/mix/partial.bin', size: 100 },
      { name: 'unknown.bin', path: '/dl/mix/unknown.bin', size: 0 },
      { name: 'default-selected.bin', path: '/dl/mix/default-selected.bin', size: 30 },
    ],
  );
});

test('task with all files skipped falls back to task-name entry (size 0, no trailing slashes)', () => {
  const noFiles = makeTask({ status: 'paused', name: 'Alpha.iso', dir: '/downloads/alpha///', files: [] });
  const allSkipped = makeTask({
    status: 'waiting',
    name: 'Beta.mkv',
    dir: 'C:\\Downloads\\beta\\',
    files: [
      makeFile({ name: 'beta.mkv', path: 'C:\\Downloads\\beta\\beta.mkv', length: 10, completedLength: 10 }),
      makeFile({ name: 'skip.mkv', path: 'C:\\Downloads\\beta\\skip.mkv', length: 10, completedLength: 0, selected: false }),
    ],
  });
  const noDir = makeTask({ status: 'error', name: 'Gamma.iso', dir: '', files: [] });

  const res = collectUnfinished([noFiles, allSkipped, noDir]);
  assert.equal(res.taskCount, 3);
  assert.equal(res.skippedTasks, 0);
  assert.deepEqual(
    res.entries.map((e) => ({ name: e.name, path: e.path, size: e.size })),
    [
      { name: 'Alpha.iso', path: '/downloads/alpha/Alpha.iso', size: 0 },
      { name: 'Beta.mkv', path: 'C:\\Downloads\\beta/Beta.mkv', size: 0 },
      { name: 'Gamma.iso', path: 'Gamma.iso', size: 0 },
    ],
  );
});

test('counts skippedTasks for tasks with no files and no task name', () => {
  const nameless = makeTask({ status: 'error', name: '', dir: '/dl', files: [] });
  const namelessAllSkipped = makeTask({
    status: 'active',
    name: '',
    dir: '/dl',
    files: [makeFile({ name: 'x.bin', path: '/dl/x.bin', length: 1, completedLength: 0, selected: false })],
  });
  const good = makeTask({ status: 'active', name: 'Good.bin', dir: '/dl', files: [] });

  const res = collectUnfinished([nameless, namelessAllSkipped, good]);
  assert.equal(res.taskCount, 3);
  assert.equal(res.skippedTasks, 2);
  assert.deepEqual(res.statusCounts, { active: 2, waiting: 0, paused: 0, error: 1 });
  assert.deepEqual(res.entries.map((e) => e.name), ['Good.bin']);
});

test('derives name from path and path from dir when missing; size defaults to 0', () => {
  const t = makeTask({
    status: 'active',
    name: 'Fallback',
    dir: '/dl/fallback/',
    files: [
      makeFile({ path: '/dl/fallback/from-path.bin', name: '', length: 120, completedLength: 12 }),
      makeFile({ path: '', name: 'from-name.bin', length: 80, completedLength: 8 }),
      makeFile({ path: '', name: 'zero-size.bin', length: 0, completedLength: 0 }),
      makeFile({ path: 'C:\\win\\basename-only.bin', name: '', length: 0, completedLength: 0 }),
    ],
  });

  const res = collectUnfinished([t]);
  assert.deepEqual(
    res.entries.map((e) => ({ name: e.name, path: e.path, size: e.size })),
    [
      { name: 'from-path.bin', path: '/dl/fallback/from-path.bin', size: 120 },
      { name: 'from-name.bin', path: '/dl/fallback/from-name.bin', size: 80 },
      { name: 'zero-size.bin', path: '/dl/fallback/zero-size.bin', size: 0 },
      { name: 'basename-only.bin', path: 'C:\\win\\basename-only.bin', size: 0 },
    ],
  );
});

test('dedupes by name + NUL + path keeping first occurrence and task order', () => {
  const t1 = makeTask({
    status: 'active',
    name: 'T1',
    files: [makeFile({ name: 'same.bin', path: '/dl/same.bin', length: 10, completedLength: 1 })],
  });
  const t2 = makeTask({
    status: 'waiting',
    name: 'T2',
    files: [
      // duplicate of t1
      makeFile({ name: 'same.bin', path: '/dl/same.bin', length: 10, completedLength: 1 }),
      // same name, different path -> kept
      makeFile({ name: 'same.bin', path: '/other/same.bin', length: 10, completedLength: 1 }),
      // different name, same path -> kept (name + NUL + path differs)
      makeFile({ name: 'other.bin', path: '/dl/same.bin', length: 10, completedLength: 1 }),
    ],
  });
  const dupA = makeTask({ status: 'paused', name: 'Dup.bin', dir: '/dl/dup', files: [] });
  const dupB = makeTask({ status: 'error', name: 'Dup.bin', dir: '/dl/dup/', files: [] });

  const res = collectUnfinished([t1, t2, dupA, dupB]);
  assert.equal(res.taskCount, 4);
  assert.equal(res.skippedTasks, 0);
  assert.deepEqual(
    res.entries.map((e) => ({ gid: e.gid, name: e.name, path: e.path })),
    [
      { gid: t1.gid, name: 'same.bin', path: '/dl/same.bin' },
      { gid: t2.gid, name: 'same.bin', path: '/other/same.bin' },
      { gid: t2.gid, name: 'other.bin', path: '/dl/same.bin' },
      { gid: dupA.gid, name: 'Dup.bin', path: '/dl/dup/Dup.bin' },
    ],
  );
});

test('export format: header, JSON lines and round-trip with quotes/newlines in file names', () => {
  const weirdName = 'He said "hi"\nnext line\\end.bin';
  const weirdPath = '/dl/weird/He said "hi"\nnext line\\end.bin';
  const t = makeTask({
    status: 'active',
    name: 'Weird',
    dir: '/dl/weird',
    files: [
      makeFile({ name: weirdName, path: weirdPath, length: 123, completedLength: 10 }),
      makeFile({ name: 'normal.bin', path: '/dl/weird/normal.bin', length: 0, completedLength: 0 }),
    ],
  });

  const collection = collectUnfinished([t]);
  const fixed = new Date('2026-03-04T05:06:07.000Z');
  const text = formatUnfinishedExport(collection, fixed);
  const rawLines = text.split('\n');
  assert.equal(rawLines[rawLines.length - 1], '');
  const lines = rawLines.slice(0, -1);
  assert.equal(lines[0], '# MODL-UNFINISHED-V1');
  assert.equal(lines[1], '# exportedAt: 2026-03-04T05:06:07.000Z');
  assert.equal(lines[2], '# tasks: 1');
  assert.equal(lines[3], '# files: 2');
  assert.equal(lines.length, 4 + 2);
  assert.ok(text.endsWith('\n') && !text.endsWith('\n\n'));
  assert.ok(!text.includes('\r'));

  const jsonLines = lines.slice(4);
  assert.ok(jsonLines.every((line) => !line.startsWith('#') && !line.includes('\n')));
  const parsed = jsonLines.map((line) => JSON.parse(line));
  assert.deepEqual(parsed, [
    { name: weirdName, path: weirdPath, size: 123 },
    { name: 'normal.bin', path: '/dl/weird/normal.bin', size: 0 },
  ]);
  assert.deepEqual(Object.keys(parsed[0]), ['name', 'path', 'size']);
  // compact one-line JSON per entry, exactly JSON.stringify({ name, path, size })
  jsonLines.forEach((line, i) => {
    assert.equal(line, JSON.stringify({ name: parsed[i].name, path: parsed[i].path, size: parsed[i].size }));
  });
  // whole text is NOT a single JSON document
  assert.throws(() => JSON.parse(text));
  // re-formatting is deterministic
  assert.equal(text, formatUnfinishedExport(collection, fixed));
});

test('empty collection produces only the 4 header lines with a single trailing newline', () => {
  const empty = collectUnfinished([]);
  assert.deepEqual(empty, {
    entries: [],
    taskCount: 0,
    skippedTasks: 0,
    statusCounts: { active: 0, waiting: 0, paused: 0, error: 0 },
  });
  const text = formatUnfinishedExport(empty, new Date('2026-01-02T03:04:05.000Z'));
  assert.equal(
    text,
    '# MODL-UNFINISHED-V1\n# exportedAt: 2026-01-02T03:04:05.000Z\n# tasks: 0\n# files: 0\n',
  );
  assert.equal(text.split('\n').length, 5);
  // also works with a Pick-shaped object (only entries + taskCount)
  const picked = formatUnfinishedExport({ entries: [], taskCount: 2 }, new Date('2026-01-02T03:04:05.000Z'));
  assert.equal(picked.split('\n')[2], '# tasks: 2');
  assert.equal(picked.split('\n')[3], '# files: 0');
});

test('unfinishedExportName uses local time in modl-unfinished-YYYYMMDD-HHMMSS.txt format', () => {
  assert.equal(unfinishedExportName(new Date(2026, 0, 2, 3, 4, 5)), 'modl-unfinished-20260102-030405.txt');
  assert.equal(unfinishedExportName(new Date(2027, 8, 9, 8, 7, 6)), 'modl-unfinished-20270909-080706.txt');
  assert.equal(unfinishedExportName(new Date(2026, 11, 31, 23, 59, 59)), 'modl-unfinished-20261231-235959.txt');
  assert.match(unfinishedExportName(), /^modl-unfinished-\d{8}-\d{6}\.txt$/);
});

test('collectFailedFiles includes all files of failed tasks (completed and unselected too), ignores other statuses', () => {
  const failed = makeTask({
    status: 'error',
    name: 'fail-task',
    dir: '/dl/fail',
    files: [
      makeFile({ name: 'done.mp4', path: '/dl/fail/done.mp4', length: 100, completedLength: 100 }),
      makeFile({ name: 'partial.mp4', path: '/dl/fail/partial.mp4', length: 200, completedLength: 20 }),
      makeFile({ name: 'skipped.mp4', path: '/dl/fail/skipped.mp4', length: 50, completedLength: 0, selected: false }),
      makeFile({ name: 'unknown.bin', path: '/dl/fail/unknown.bin', length: 0, completedLength: 0 }),
    ],
  });
  const active = makeTask({
    status: 'active',
    name: 'live-task',
    files: [makeFile({ name: 'live.mp4', path: '/dl/live.mp4', length: 10, completedLength: 0 })],
  });
  const complete = makeTask({
    status: 'complete',
    name: 'done-task',
    files: [makeFile({ name: 'ok.mp4', path: '/dl/ok.mp4', length: 10, completedLength: 10 })],
  });
  const collection = collectFailedFiles([failed, active, complete]);
  assert.equal(collection.taskCount, 1);
  assert.equal(collection.skippedTasks, 0);
  assert.deepEqual(collection.statusCounts, { active: 0, waiting: 0, paused: 0, error: 1 });
  assert.deepEqual(collection.entries.map((entry) => entry.name), ['done.mp4', 'partial.mp4', 'skipped.mp4', 'unknown.bin']);
  assert.deepEqual(collection.entries.map((entry) => entry.size), [100, 200, 50, 0]);
  assert.ok(collection.entries.every((entry) => entry.gid === failed.gid));
});

test('collectFailedFiles falls back to the task name, skips nameless empty tasks, and dedups entries', () => {
  const noFiles = makeTask({ status: 'error', name: 'Magnet Fail', dir: '/dl/mag', files: [] });
  const nameless = makeTask({ status: 'error', name: '', dir: '/dl/empty', files: [] });
  const dup = makeTask({
    status: 'error',
    name: 'dup-task',
    dir: '/dl/dup',
    files: [
      makeFile({ name: 'same.bin', path: '/dl/dup/same.bin', length: 5, completedLength: 0 }),
      makeFile({ name: 'same.bin', path: '/dl/dup/same.bin', length: 5, completedLength: 5 }),
    ],
  });
  const collection = collectFailedFiles([noFiles, nameless, dup]);
  assert.equal(collection.taskCount, 3);
  assert.equal(collection.skippedTasks, 1);
  assert.deepEqual(
    collection.entries.map((entry) => ({ name: entry.name, path: entry.path, size: entry.size })),
    [
      { name: 'Magnet Fail', path: '/dl/mag/Magnet Fail', size: 0 },
      { name: 'same.bin', path: '/dl/dup/same.bin', size: 5 },
    ],
  );
});

test('collectFailedFiles output can be formatted for PikPakWeb with failed counts in the header', () => {
  const failed = makeTask({
    status: 'error',
    name: 'task',
    files: [makeFile({ name: 'a.mp4 ltx', path: '/dl/a.mp4 ltx', length: 9, completedLength: 9 })],
  });
  const text = formatUnfinishedExport(collectFailedFiles([failed]), new Date('2026-01-01T00:00:00.000Z'));
  assert.equal(
    text,
    '# MODL-UNFINISHED-V1\n# exportedAt: 2026-01-01T00:00:00.000Z\n# tasks: 1\n# files: 1\n' +
      '{"name":"a.mp4 ltx","path":"/dl/a.mp4 ltx","size":9}\n',
  );
});

console.log(`\n${passed} tests passed`);
