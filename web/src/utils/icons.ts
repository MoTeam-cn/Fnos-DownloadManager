import { t as tr } from '@/i18n';
import {
  mdiArchiveOutline, mdiDisc, mdiFileDocumentOutline, mdiFileImageOutline, mdiFileOutline, mdiFilmstrip,
  mdiFolderOutline, mdiMagnet, mdiMusicNote, mdiFileCodeOutline, mdiDownloadOutline,
} from '@mdi/js';
import type { Task, TaskKind } from '@/types/api';

export type FileCategory = 'video' | 'audio' | 'archive' | 'disc' | 'document' | 'image' | 'code' | 'magnet' | 'torrent' | 'file';

const EXT_CATEGORY: Record<string, FileCategory> = {
  mkv: 'video', mp4: 'video', avi: 'video', mov: 'video', wmv: 'video', webm: 'video', m4v: 'video', ts: 'video', rmvb: 'video', flv: 'video',
  mp3: 'audio', flac: 'audio', wav: 'audio', aac: 'audio', m4a: 'audio', ogg: 'audio', ape: 'audio',
  zip: 'archive', rar: 'archive', '7z': 'archive', tar: 'archive', gz: 'archive', xz: 'archive', zst: 'archive', bz2: 'archive',
  iso: 'disc', img: 'disc', dmg: 'disc',
  pdf: 'document', epub: 'document', mobi: 'document', azw3: 'document', doc: 'document', docx: 'document', txt: 'document', md: 'document', ppt: 'document', pptx: 'document', xls: 'document', xlsx: 'document',
  png: 'image', jpg: 'image', jpeg: 'image', gif: 'image', webp: 'image', svg: 'image', bmp: 'image',
  exe: 'code', msi: 'code', appimage: 'code', deb: 'code', rpm: 'code', apk: 'code', jar: 'code', sh: 'code', py: 'code', js: 'code',
};

export function fileCategory(name: string): FileCategory {
  const clean = name.split(/[?#]/)[0] ?? '';
  const ext = clean.includes('.') ? clean.slice(clean.lastIndexOf('.') + 1).toLowerCase() : '';
  return EXT_CATEGORY[ext] ?? 'file';
}

export function categoryForTask(task: Task): FileCategory {
  if (task.kind === 'magnet') return task.metaPending ? 'magnet' : fileCategory(task.name || task.files[0]?.name || '');
  if (task.kind === 'torrent') return 'torrent';
  return fileCategory(task.name || task.files[0]?.name || '');
}

export function iconForCategory(cat: FileCategory): string {
  switch (cat) {
    case 'video': return mdiFilmstrip;
    case 'audio': return mdiMusicNote;
    case 'archive': return mdiArchiveOutline;
    case 'disc': return mdiDisc;
    case 'document': return mdiFileDocumentOutline;
    case 'image': return mdiFileImageOutline;
    case 'code': return mdiFileCodeOutline;
    case 'magnet': return mdiMagnet;
    case 'torrent': return mdiDownloadOutline;
    default: return mdiFileOutline;
  }
}

export function iconForTask(task: Task): string {
  return iconForCategory(categoryForTask(task));
}

export function iconForDir(): string { return mdiFolderOutline; }

export function kindLabel(kind: TaskKind): string {
  switch (kind) {
    case 'magnet': return tr('磁力链接');
    case 'torrent': return tr('种子文件');
    case 'ftp': return 'FTP';
    default: return tr('HTTP 下载');
  }
}

