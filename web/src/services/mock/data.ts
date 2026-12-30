import type { ApiToken, AppSettings, AuditEntry, Task, TaskFile, TaskKind } from '@/types/api';

const MB = 1024 * 1024;
const GB = 1024 * MB;
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

export const AUTHORIZED_DIRS: string[] = ['/vol1/1000/Downloads', '/vol1/1000/Media', '/vol2/PT'];

export const DEFAULT_SETTINGS: AppSettings = {
  default_dir: '/vol1/1000/Downloads',
  max_concurrent: 2,
  global_download_limit: 0,
  split: 5,
  max_connection_per_server: 5,
  file_allocation: 'falloc',
  listen_port: 16800,
  allowed_origins: ['https://pikpak-web-8dq.pages.dev'],
};

function hash32(input: string, seed: number): number {
  let h = seed >>> 0;
  for (let i = 0; i < input.length; i += 1) {
    h ^= input.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
    h = (h ^ (h >>> 13)) >>> 0;
  }
  return h >>> 0;
}

export function makeGid(seed: string): string {
  const a = hash32(seed, 0x811c9dc5).toString(16).padStart(8, '0');
  const b = hash32(`${seed}#2`, 0x9e3779b9).toString(16).padStart(8, '0');
  return `${a}${b}`;
}

function iso(ms: number): string { return new Date(ms).toISOString(); }

function torrentFiles(dir: string, name: string, total: number, count: number, completedRatio = 1): TaskFile[] {
  const files: TaskFile[] = [];
  const dot = name.lastIndexOf('.');
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const ext = dot > 0 ? name.slice(dot) : '';
  for (let i = 0; i < count; i += 1) {
    const fileName = count === 1 ? name : `${stem}.part${String(i + 1).padStart(2, '0')}${ext}`;
    const length = Math.floor(total / count);
    files.push({
      index: i,
      path: `${dir}/${fileName}`,
      name: fileName,
      length,
      completedLength: Math.floor(length * completedRatio),
    });
  }
  return files;
}

interface ActiveDef {
  name: string; total: number; ratio: number; speed: number; minutesAgo: number; dir: string; uri: string; connections?: number;
}

const ACTIVE_DEFS: ActiveDef[] = [
  { name: '流浪地球3.2027.2160p.WEB-DL.H265.DDP5.1-OurTV.mkv', total: 18.6 * GB, ratio: 0.423, speed: 24.3 * MB, minutesAgo: 38, dir: '/vol1/1000/Downloads/电影', uri: 'https://cdn.mo-mirror.example/releases/2027/wandering-earth-3-2160p.mkv', connections: 8 },
  { name: 'DeepSeek-V4.1-权重与推理脚本合集.7z', total: 6.8 * GB, ratio: 0.71, speed: 11.2 * MB, minutesAgo: 25, dir: '/vol1/1000/Downloads/模型', uri: 'https://hf-mirror.example/DeepSeek-V4.1/weights-and-inference-scripts.7z', connections: 6 },
  { name: 'ubuntu-26.04-desktop-amd64.iso', total: 5.9 * GB, ratio: 0.63, speed: 9.8 * MB, minutesAgo: 20, dir: '/vol1/1000/Downloads/系统镜像', uri: 'https://mirrors.example.edu.cn/ubuntu-releases/26.04/ubuntu-26.04-desktop-amd64.iso', connections: 5 },
];

const MAGNET_DEFS: { dn: string; xl: number; minutesAgo: number; dir: string; btih: string; readyInMs: number }[] = [
  { dn: '沙丘：第三部.Dune.Part.Three.2026.1080p.WEB-DL.DDP5.1.H265.mkv', xl: Math.round(9.4 * GB), minutesAgo: 0.8, dir: '/vol1/1000/Downloads/电影', btih: '7c2e9a4f1b6d8e0a3c5f7b9d1e2a4c6f8b0d2e4a', readyInMs: 9_000 },
  { dn: '2027 前端开发大会全程录屏（含字幕）.mp4', xl: Math.round(3.2 * GB), minutesAgo: 0.2, dir: '/vol1/1000/Downloads/文档', btih: 'b4d1f7c9a2e6c8f0d3b5a7e9c1f3b5d7a9c1e3f5', readyInMs: 15_000 },
];

const WAITING_DEFS: { name: string; total: number; minutesAgo: number; dir: string; uri: string; kind?: TaskKind }[] = [
  { name: 'The.Last.of.Us.S02E03.1080p.AMZN.WEB-DL.H264-RARBG.mkv', total: 2.1 * GB, minutesAgo: 74, dir: '/vol1/1000/Media/剧集', uri: 'https://cdn.mo-mirror.example/series/tlou/s02e03.mkv' },
  { name: '统计学习导论_ISLR_第二版.pdf', total: 18.2 * MB, minutesAgo: 66, dir: '/vol1/1000/Downloads/电子书', uri: 'https://files.example.org/books/islr-2e-cn.pdf' },
  { name: 'Adobe.Creative.Cloud.2027.全套书签与插件.zip', total: 4.8 * GB, minutesAgo: 58, dir: '/vol1/1000/Downloads/软件', uri: 'https://dl.example.net/packs/adobe-cc-2027-extras.zip' },
  { name: '星际穿越.2014.IMAX.2160p.BluRay.REMUX.HEVC.mkv', total: 61.2 * GB, minutesAgo: 50, dir: '/vol1/1000/Downloads/电影', uri: 'https://cdn.mo-mirror.example/movies/interstellar-imax-2160p-remux.mkv' },
  { name: 'Blender-5.1.0-linux-x64.tar.xz', total: 342 * MB, minutesAgo: 41, dir: '/vol2/PT/工具', uri: 'https://mirror.example.org/blender/release/Blender5.1/blender-5.1.0-linux-x64.tar.xz' },
  { name: '国家地理纪录片合集.4K.HDR.2019-2026.ISO', total: 128.4 * GB, minutesAgo: 33, dir: '/vol2/PT/纪录片', uri: 'https://pt.example.org/downloads/natgeo-collection-4k.iso' },
  { name: 'RustRover-2027.1.exe', total: 1.3 * GB, minutesAgo: 22, dir: '/vol1/1000/Downloads/软件', uri: 'https://download.example.com/tools/rustrover-2027.1.exe' },
  { name: 'City.Pop.1980-1995.FLAC.合集.zip', total: 7.6 * GB, minutesAgo: 11, dir: '/vol1/1000/Media/音乐', uri: 'https://files.example.org/music/city-pop-1980-1995-flac.zip' },
];

const PAUSED_DEFS: { name: string; total: number; ratio: number; hoursAgo: number; dir: string; uri: string }[] = [
  { name: '2026年度设计素材包（字体+模板+图标）.zip', total: 12.4 * GB, ratio: 0.12, hoursAgo: 3.2, dir: '/vol1/1000/Downloads/设计', uri: 'https://dl.example.net/design/2026-bundle.zip' },
  { name: '塞尔达传说：王国之泪.OST.2023.FLAC.rar', total: 1.8 * GB, ratio: 0.35, hoursAgo: 5.6, dir: '/vol1/1000/Media/音乐', uri: 'https://files.example.org/music/totk-ost-flac.rar' },
  { name: 'Kubernetes.The.Hard.Way.2nd.Edition.pdf', total: 24.6 * MB, ratio: 0.64, hoursAgo: 8.1, dir: '/vol1/1000/Downloads/电子书', uri: 'https://files.example.org/books/k8s-the-hard-way-2e.pdf' },
  { name: 'Windows.11.25H2.中文版.ISO', total: 5.6 * GB, ratio: 0.08, hoursAgo: 11.4, dir: '/vol1/1000/Downloads/系统镜像', uri: 'https://mirror.example.org/win11/Windows.11.25H2.zh-cn.iso' },
];

interface CompletedDef {
  name: string; total: number; dir: string; completedAgoMin: number; tookMin: number; torrentFiles?: number; uri?: string;
}

const COMPLETED_DEFS: CompletedDef[] = [
  { name: '奥本海默.2023.2160p.UHD.BluRay.REMUX.HDR.HEVC.mkv', total: 68.4 * GB, dir: '/vol1/1000/Media/电影', completedAgoMin: 160, tookMin: 132, uri: 'https://cdn.mo-mirror.example/movies/oppenheimer-2160p-remux.mkv' },
  { name: '三体.2024.4K.WEB-DL.H265.全30集.mkv', total: 86.2 * GB, dir: '/vol1/1000/Media/剧集', completedAgoMin: 310, tookMin: 205, torrentFiles: 30 },
  { name: 'Ubuntu.26.04.Server.多架构镜像合集.iso', total: 7.9 * GB, dir: '/vol1/1000/Downloads/系统镜像', completedAgoMin: 472, tookMin: 36, torrentFiles: 3 },
  { name: 'AI.Agents.in.Action.2026.pdf', total: 14.8 * MB, dir: '/vol1/1000/Downloads/电子书', completedAgoMin: 528, tookMin: 1, uri: 'https://files.example.org/books/ai-agents-in-action-2026.pdf' },
  { name: 'Rust-1.92.0-x86_64-unknown-linux-gnu.tar.xz', total: 182 * MB, dir: '/vol2/PT/工具', completedAgoMin: 614, tookMin: 4, uri: 'https://static.rust-lang.example/dist/rust-1.92.0-x86_64-unknown-linux-gnu.tar.xz' },
  { name: 'The.Bear.S04E01-E08.1080p.WEB-DL.H264.mkv', total: 14.3 * GB, dir: '/vol1/1000/Media/剧集', completedAgoMin: 744, tookMin: 48, torrentFiles: 8 },
  { name: 'TypeScript.Deep.Dive.2026.epub', total: 6.2 * MB, dir: '/vol1/1000/Downloads/电子书', completedAgoMin: 806, tookMin: 1, uri: 'https://files.example.org/books/typescript-deep-dive-2026.epub' },
  { name: 'Pixar.Short.Films.Collection.1080p.BluRay.x264-GROUP.mkv', total: 8.4 * GB, dir: '/vol1/1000/Media/电影', completedAgoMin: 906, tookMin: 41, uri: 'https://cdn.mo-mirror.example/movies/pixar-shorts-collection.mkv' },
  { name: 'Photoshop.2027.v28.0.1.中文版.7z', total: 3.1 * GB, dir: '/vol1/1000/Downloads/软件', completedAgoMin: 1012, tookMin: 19, uri: 'https://dl.example.net/apps/photoshop-2027-28.0.1-cn.7z' },
  { name: 'Claude.Code.实战手册.v2.pdf', total: 22.4 * MB, dir: '/vol1/1000/Downloads/电子书', completedAgoMin: 1146, tookMin: 2, uri: 'https://files.example.org/books/claude-code-in-practice-v2.pdf' },
  { name: '孤独摇滚！.2022.BDRip.1080p.FLAC.全12话.mkv', total: 18.2 * GB, dir: '/vol1/1000/Media/剧集', completedAgoMin: 1250, tookMin: 74, torrentFiles: 12 },
  { name: 'City.Pop.80s.精选.Vol.2.FLAC.zip', total: 3.6 * GB, dir: '/vol1/1000/Media/音乐', completedAgoMin: 1384, tookMin: 16, uri: 'https://files.example.org/music/city-pop-80s-vol2-flac.zip' },
  { name: 'Vue.3.实战指南.第3版.epub', total: 8.9 * MB, dir: '/vol1/1000/Downloads/电子书', completedAgoMin: 1502, tookMin: 1, uri: 'https://files.example.org/books/vue3-in-action-3e.epub' },
  { name: 'Debian.13.1.0.amd64.netinst.iso', total: 720 * MB, dir: '/vol1/1000/Downloads/系统镜像', completedAgoMin: 1622, tookMin: 6, uri: 'https://mirrors.example.edu.cn/debian/dists/13.1.0/amd64/iso-cd/debian-13.1.0-amd64-netinst.iso' },
  { name: '瞬息全宇宙.Everything.Everywhere.All.at.Once.2022.2160p.mkv', total: 26.8 * GB, dir: '/vol1/1000/Media/电影', completedAgoMin: 1748, tookMin: 88, uri: 'https://cdn.mo-mirror.example/movies/eeaao-2022-2160p.mkv' },
  { name: '大语言模型原理与工程实践.pdf', total: 31.2 * MB, dir: '/vol1/1000/Downloads/电子书', completedAgoMin: 1892, tookMin: 2, uri: 'https://files.example.org/books/llm-principles-and-engineering.pdf' },
  { name: 'Notion.模板.2026.创作者合集.zip', total: 486 * MB, dir: '/vol1/1000/Downloads/文档', completedAgoMin: 2016, tookMin: 7, uri: 'https://dl.example.net/templates/notion-creator-bundle-2026.zip' },
  { name: 'zed-linux-x86_64.tar.gz', total: 83 * MB, dir: '/vol2/PT/工具', completedAgoMin: 2184, tookMin: 3, uri: 'https://github-releases.example/zed-industries/zed/zed-linux-x86_64.tar.gz' },
  { name: 'Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.H265.mkv', total: 22.4 * GB, dir: '/vol1/1000/Media/电影', completedAgoMin: 2352, tookMin: 78, uri: 'https://cdn.mo-mirror.example/movies/dune-part-two-2160p.mkv' },
  { name: '独立游戏原声带.2026.FLAC.合集.zip', total: 4.2 * GB, dir: '/vol1/1000/Media/音乐', completedAgoMin: 2556, tookMin: 17, uri: 'https://files.example.org/music/indie-game-soundtracks-2026-flac.zip' },
  { name: 'Google.Takeout.相册备份.2026-11.zip', total: 42.1 * GB, dir: '/vol1/1000/Downloads/文档', completedAgoMin: 2804, tookMin: 140, torrentFiles: 12 },
  { name: 'fnOS.应用开发文档离线版.zip', total: 56 * MB, dir: '/vol1/1000/Downloads/文档', completedAgoMin: 3108, tookMin: 2, uri: 'https://docs.example.org/fnos-dev-docs-offline.zip' },
  { name: '三体广播剧.全季.2026.FLAC.zip', total: 6.8 * GB, dir: '/vol1/1000/Media/音乐', completedAgoMin: 3920, tookMin: 28, uri: 'https://files.example.org/audio/three-body-radio-drama-flac.zip' },
];

const FAILED_DEFS: { name: string; total: number; ratio: number; minutesAgo: number; dir: string; errorCode: number; error: string; uri: string }[] = [
  { name: 'Photoshop.2027.v28.0.1.中文版.7z', total: 3.1 * GB, ratio: 0, minutesAgo: 122, dir: '/vol1/1000/Downloads/软件', errorCode: 13, error: '同名文件已存在，未覆盖', uri: 'https://dl.example.net/apps/photoshop-2027-28.0.1-cn.7z' },
  { name: '2026-12-28_系统备份.tar.zst', total: 23.4 * GB, ratio: 0.315, minutesAgo: 318, dir: '/vol1/1000/Backups', errorCode: 16, error: '写入失败：磁盘空间不足', uri: 'https://backup.example.org/snapshots/2026-12-28-system-backup.tar.zst' },
  { name: 'linux-gaming-driver-2027.01.iso', total: 4.6 * GB, ratio: 0, minutesAgo: 1_470, dir: '/vol1/1000/Downloads/系统镜像', errorCode: 20, error: '连接下载源超时，已重试 5 次', uri: 'https://drivers.example.org/linux/gaming-driver-2027.01.iso' },
];

export function createSeedTasks(now = Date.now()): Task[] {
  const tasks: Task[] = [];
  const push = (t: Task) => tasks.push(t);

  for (const d of ACTIVE_DEFS) {
    const completed = Math.round(d.total * d.ratio);
    push({
      gid: makeGid(`active:${d.name}`), name: d.name, kind: 'http', status: 'active',
      totalBytes: Math.round(d.total), completedBytes: completed, downloadSpeed: d.speed, uploadSpeed: 0,
      etaSeconds: Math.round((d.total - completed) / d.speed), connections: d.connections ?? 6,
      dir: d.dir, errorCode: null, error: null, filesCount: 1, files: [], queuePosition: null,
      addedAt: iso(now - d.minutesAgo * MIN), uris: [d.uri],
    });
  }

  for (const d of MAGNET_DEFS) {
    push({
      gid: makeGid(`magnet:${d.btih}`), name: '', kind: 'magnet', status: 'active',
      totalBytes: 0, completedBytes: 0, downloadSpeed: 0, uploadSpeed: 0, etaSeconds: null, connections: 0,
      dir: d.dir, errorCode: null, error: null, filesCount: 0, files: [], queuePosition: null,
      addedAt: iso(now - d.minutesAgo * MIN), uris: [`magnet:?xt=urn:btih:${d.btih}&dn=${encodeURIComponent(d.dn)}&xl=${d.xl}`],
      metaPending: true, metaReadyAt: now + d.readyInMs,
    });
  }

  WAITING_DEFS.forEach((d, index) => {
    push({
      gid: makeGid(`waiting:${d.name}`), name: d.name, kind: d.kind ?? 'http', status: 'waiting',
      totalBytes: Math.round(d.total), completedBytes: 0, downloadSpeed: 0, uploadSpeed: 0, etaSeconds: null, connections: 0,
      dir: d.dir, errorCode: null, error: null, filesCount: 1, files: [], queuePosition: index + 1,
      addedAt: iso(now - d.minutesAgo * MIN), uris: [d.uri],
    });
  });

  for (const d of PAUSED_DEFS) {
    push({
      gid: makeGid(`paused:${d.name}`), name: d.name, kind: 'http', status: 'paused',
      totalBytes: Math.round(d.total), completedBytes: Math.round(d.total * d.ratio), downloadSpeed: 0, uploadSpeed: 0,
      etaSeconds: null, connections: 0, dir: d.dir, errorCode: null, error: null, filesCount: 1, files: [], queuePosition: null,
      addedAt: iso(now - d.hoursAgo * HOUR), uris: [d.uri],
    });
  }

  for (const d of COMPLETED_DEFS) {
    const total = Math.round(d.total);
    const completedAt = now - d.completedAgoMin * MIN;
    const addedAt = completedAt - Math.max(d.tookMin, 1) * MIN;
    const count = d.torrentFiles ?? 1;
    const files = d.torrentFiles ? torrentFiles(d.dir, d.name, total, d.torrentFiles, 1) : [];
    push({
      gid: makeGid(`completed:${d.name}`), name: d.name, kind: d.torrentFiles ? 'torrent' : 'http', status: 'complete',
      totalBytes: total, completedBytes: total, downloadSpeed: 0, uploadSpeed: 0, etaSeconds: 0, connections: 0,
      dir: d.dir, errorCode: null, error: null, filesCount: count, files, queuePosition: null,
      addedAt: iso(addedAt), completedAt: iso(completedAt),
      uris: d.torrentFiles ? [`magnet:?xt=urn:btih:${makeGid(`torrent:${d.name}`)}${makeGid(`torrent2:${d.name}`)}&dn=${encodeURIComponent(d.name)}`] : [d.uri ?? ''],
    });
  }

  for (const d of FAILED_DEFS) {
    push({
      gid: makeGid(`failed:${d.name}`), name: d.name, kind: 'http', status: 'error',
      totalBytes: Math.round(d.total), completedBytes: Math.round(d.total * d.ratio), downloadSpeed: 0, uploadSpeed: 0,
      etaSeconds: null, connections: 0, dir: d.dir, errorCode: d.errorCode, error: d.error, filesCount: 1, files: [],
      queuePosition: null, addedAt: iso(now - d.minutesAgo * MIN), uris: [d.uri],
    });
  }

  // 让种子数据遵守默认并发上限：默认 2 时，多出的 active 种子任务排到等待队列末尾，
  // 避免 mock 初始就出现「并发 5 / 上限 2」的矛盾；排队序号按加入时间重排。
  const maxActive = Math.max(1, DEFAULT_SETTINGS.max_concurrent);
  const seedActive = tasks
    .filter((t) => t.status === 'active')
    .sort((a, b) => new Date(a.addedAt ?? 0).getTime() - new Date(b.addedAt ?? 0).getTime());
  const keepActive = new Set(seedActive.slice(0, maxActive).map((t) => t.gid));
  for (const t of seedActive) {
    if (keepActive.has(t.gid)) continue;
    t.status = 'waiting';
    t.queuePosition = null;
    t.connections = 0;
    t.downloadSpeed = 0;
    t.etaSeconds = null;
  }
  const seedWaiting = tasks
    .filter((t) => t.status === 'waiting')
    .sort((a, b) => new Date(a.addedAt ?? 0).getTime() - new Date(b.addedAt ?? 0).getTime());
  seedWaiting.forEach((t, index) => { t.queuePosition = index + 1; });

  return tasks;
}

export function createSeedTokens(now = Date.now()): ApiToken[] {
  return [
    {
      id: 'tok_9f3a1c4e', name: 'PikPakWeb 推送', token_prefix: 'mdl_7Kq2', scopes: ['read', 'add'],
      allowed_dirs: ['/vol1/1000/Downloads'], expires_at: null,
      last_used_at: iso(now - 2 * MIN), last_used_ip: '192.168.1.37', created_at: iso(now - 21 * DAY), disabled: false,
    },
    {
      id: 'tok_4b8d2e6f', name: '家里的 AriaNg', token_prefix: 'mdl_Hn4v', scopes: ['read'],
      allowed_dirs: ['/vol1/1000/Downloads', '/vol1/1000/Media'], expires_at: null,
      last_used_at: iso(now - 9 * DAY), last_used_ip: '192.168.1.24', created_at: iso(now - 60 * DAY), disabled: false,
    },
    {
      id: 'tok_1a7c5b3d', name: '下载机监控', token_prefix: 'mdl_Pc8s', scopes: ['read'],
      allowed_dirs: ['/vol1/1000/Downloads'], expires_at: null,
      last_used_at: iso(now - 38 * DAY), last_used_ip: '192.168.1.50', created_at: iso(now - 70 * DAY), disabled: true,
    },
    {
      id: 'tok_6e2f8a0b', name: '临时迁移脚本', token_prefix: 'mdl_Rz6m', scopes: ['read', 'add', 'control'],
      allowed_dirs: ['/vol1/1000/Downloads', '/vol2/PT'], expires_at: iso(now - 4 * DAY),
      last_used_at: iso(now - 5 * DAY), last_used_ip: '192.168.1.37', created_at: iso(now - 20 * DAY), disabled: false,
    },
  ];
}

export function createSeedActivity(now = Date.now()): AuditEntry[] {
  const defs: Array<[number, AuditEntry['kind'], AuditEntry['outcome'], string, string | null, string, string?]> = [
    [0.4, 'rpc', 'ok', 'aria2.tellActive', 'PikPakWeb 推送', '192.168.1.37'],
    [0.9, 'rpc', 'ok', 'aria2.getGlobalStat', 'PikPakWeb 推送', '192.168.1.37'],
    [2.2, 'rpc', 'ok', 'aria2.tellWaiting', 'PikPakWeb 推送', '192.168.1.37'],
    [5.0, 'rpc', 'denied', 'aria2.pause', '家里的 AriaNg', '192.168.1.24', 'requires scope control · -32003'],
    [9.5, 'rpc', 'ok', 'aria2.tellActive', 'PikPakWeb 推送', '192.168.1.37'],
    [14.0, 'rpc', 'denied', 'aria2.addUri', '下载机监控', '192.168.1.50', 'token disabled · -32002'],
    [23.5, 'rpc', 'ok', 'aria2.getVersion', null, '192.168.1.24'],
    [35.0, 'rpc', 'ok', 'aria2.tellStopped', 'PikPakWeb 推送', '192.168.1.37'],
    [52.0, 'rpc', 'error', 'aria2.addUri', 'PikPakWeb 推送', '192.168.1.37', 'directory not allowed · -32004'],
    [78.0, 'rpc', 'ok', 'aria2.tellActive', 'PikPakWeb 推送', '192.168.1.37'],
    [118.0, 'token', 'ok', 'token.create', null, '192.168.1.37', '创建凭据「PikPakWeb 推送」'],
    [240.0, 'rpc', 'ok', 'aria2.getVersion', null, '192.168.1.24'],
  ];
  return defs.map(([mins, kind, outcome, method, token, ip, note], i) => ({
    id: `aud_${String(i).padStart(3, '0')}${makeGid(`${mins}:${method}:${i}`).slice(0, 6)}`,
    at: iso(now - mins * MIN), kind, outcome, method, token_name: token, ip, ...(note ? { note } : {}),
  }));
}

export const MOCK_DB_VERSION = 3;

