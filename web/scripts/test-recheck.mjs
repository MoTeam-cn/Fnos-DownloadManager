// Run with: node scripts/test-recheck.mjs (from web/). Uses Node 24 native TypeScript stripping.
import assert from 'node:assert/strict';
import {
  collectRecheckEntries,
  recheckExportName,
  recheckPresetRange,
  recheckReasonLabel,
  toDateTimeLocalValue,
  toIsoFromDateTimeLocal,
} from '../src/utils/recheck.ts';
import { formatUnfinishedExport, UNFINISHED_EXPORT_MAGIC } from '../src/utils/unfinished.ts';

let pass = 0;
function check(name, cond, extra) {
  if (cond) { pass += 1; console.log('PASS ' + name); }
  else {
    console.log('FAIL ' + name + (extra === undefined ? '' : ' -> ' + JSON.stringify(extra)));
    process.exitCode = 1;
  }
}
function eq(name, actual, expected) {
  const a = JSON.stringify(actual); const b = JSON.stringify(expected);
  check(name, a === b, { actual, expected });
}

const now = new Date(2027, 0, 1, 16, 40, 0);
eq('datetime-local formats local time with seconds', toDateTimeLocalValue(now), '2027-01-01T16:40:00');
eq('datetime-local round-trips to an RFC 3339 instant', new Date(toIsoFromDateTimeLocal('2027-01-01T16:40:00')).getTime(), now.getTime());
eq('empty datetime-local means no bound', toIsoFromDateTimeLocal(''), undefined);
eq('invalid datetime-local is rejected', toIsoFromDateTimeLocal('not-a-date'), undefined);

eq('today preset starts at local midnight', recheckPresetRange('today', now), { from: '2027-01-01T00:00:00', to: '2027-01-01T16:40:00' });
eq('24h preset subtracts 24 hours', recheckPresetRange('24h', now), { from: '2026-12-31T16:40:00', to: '2027-01-01T16:40:00' });
eq('7d preset subtracts 7 days', recheckPresetRange('7d', now), { from: '2026-12-25T16:40:00', to: '2027-01-01T16:40:00' });
eq('all preset clears both bounds', recheckPresetRange('all', now), { from: '', to: '' });

const entry = (gid, name, path) => ({ gid, addedAt: '2026-12-30T16:30:48Z', source: 'http', dir: '/vol1/1000/Common/美味', name, path });
const missing = [
  entry('g1', 'a.mp4', '/vol1/1000/Common/美味/a.mp4'),
  entry('g2', 'a.mp4', '/vol1/1000/Common/美味/a.mp4'),
  entry('g3', 'b.mp4', '/vol1/1000/Common/美味/b.mp4'),
  entry('g4', ' B.MP4 ', '/vol1/1000/Common/美味/b.mp4'),
];
const collected = collectRecheckEntries({ missingEntries: missing });
eq('duplicate missing records export one file', collected.entries.map((item) => item.name), ['a.mp4', 'b.mp4']);
eq('taskCount counts all missing records', collected.taskCount, 4);
eq('files counts deduplicated entries', collected.files, 2);
eq('entries carry gid, path, and zero size', collected.entries[0], { gid: 'g1', name: 'a.mp4', path: '/vol1/1000/Common/美味/a.mp4', size: 0 });

const exported = formatUnfinishedExport(collected, new Date('2027-01-01T08:40:00.000Z'));
const lines = exported.trim().split('\n');
eq('export magic stays PikPakWeb-compatible', lines[0], UNFINISHED_EXPORT_MAGIC);
check('export header counts missing tasks and unique files', exported.includes('# tasks: 4') && exported.includes('# files: 2'), exported.slice(0, 160));
eq('export has one JSON entry per unique file', lines.slice(4).map((line) => JSON.parse(line)), [
  { name: 'a.mp4', path: '/vol1/1000/Common/美味/a.mp4', size: 0 },
  { name: 'b.mp4', path: '/vol1/1000/Common/美味/b.mp4', size: 0 },
]);

eq('export filename uses local timestamp', recheckExportName(now), 'modl-recheck-20270101-164000.txt');
eq('reason labels cover every backend code', ['no_dir', 'no_filename', 'awaiting_confirmation', 'no_authorized_dir', 'dir_not_authorized', 'path_unsafe', 'dir_unavailable', 'check_failed'].map(recheckReasonLabel), [
  '未找到保存目录', '未找到文件名', '磁链任务尚未确认', '没有已授权的下载目录', '保存目录当前未授权', '路径不安全', '保存目录不可用', '读取文件状态失败',
]);
eq('unknown reason code falls back to itself', recheckReasonLabel('future_code'), 'future_code');

console.log(pass + ' tests passed');
