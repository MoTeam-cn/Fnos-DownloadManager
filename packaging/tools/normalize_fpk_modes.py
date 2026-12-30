#!/usr/bin/env python3
"""Normalize file modes inside a fnpack 1.3.4 .fpk built on Windows.

Windows fnpack writes every tar member as 0666 (no POSIX execute bits). fnOS
extracts app.tgz and expects cmd/*, aria2/aria2-next and server/modl-server to
be executable. This tool rewrites only tar metadata and the manifest checksum;
file contents are left byte-for-byte identical:

  * directories: 0755
  * cmd/*, aria2/aria2-next, server/modl-server: 0755
  * every other file: 0644
  * manifest.checksum = md5(app.tgz)  (the same rule fnpack uses)

Usage: python packaging/tools/normalize_fpk_modes.py RAW.fpk OUT.fpk
"""
import gzip, hashlib, io, re, sys, tarfile

EXEC_OUTER = {
    'cmd/main', 'cmd/install_init', 'cmd/install_callback', 'cmd/upgrade_init',
    'cmd/upgrade_callback', 'cmd/uninstall_init', 'cmd/uninstall_callback',
    'cmd/config_init', 'cmd/config_callback',
}
EXEC_INNER = {'aria2/aria2-next', 'server/modl-server'}


def load(raw):
    with tarfile.open(fileobj=io.BytesIO(gzip.decompress(raw)), mode='r:') as t:
        return [(m, t.extractfile(m).read() if m.isfile() else None) for m in t.getmembers()]


def dump(entries):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode='w', format=tarfile.USTAR_FORMAT) as t:
        for m, data in entries:
            t.addfile(m, io.BytesIO(data) if data is not None else None)
    return buf.getvalue()


def gz(data):
    buf = io.BytesIO()
    with gzip.GzipFile(filename='', mode='wb', fileobj=buf, mtime=0, compresslevel=9) as z:
        z.write(data)
    return buf.getvalue()


def normalize(entries, exec_names):
    for m, _ in entries:
        if m.isdir():
            m.mode = 0o755
        elif m.isfile():
            m.mode = 0o755 if m.name in exec_names else 0o644
        else:
            raise SystemExit('unexpected tar member type: ' + m.name)


def main(src, dst):
    raw = open(src, 'rb').read()
    outer = load(raw)
    assert outer[0][0].name == 'app.tgz', 'unexpected first member'
    old_app = outer[0][1]
    inner = load(old_app)
    normalize(inner, EXEC_INNER)
    new_app = gz(dump(inner))

    # fnpack manifest rule: checksum = md5(app.tgz). Verify the old value first.
    mi = next(i for i, (m, _) in enumerate(outer) if m.name == 'manifest')
    man = outer[mi][1].decode('utf-8')
    mm = re.search(r'(?m)^checksum(\s*)=(\s*)([0-9a-fA-F]{32})(\r?)$', man)
    if not mm:
        raise SystemExit('manifest has no checksum line')
    if mm.group(3).lower() != hashlib.md5(old_app).hexdigest():
        raise SystemExit('manifest checksum does not match md5(app.tgz); refusing to rewrite')
    new_man = (man[:mm.start(3)] + hashlib.md5(new_app).hexdigest() + man[mm.end(3):]).encode('utf-8')

    outer[0] = (outer[0][0], new_app)
    outer[0][0].size = len(new_app)
    outer[mi] = (outer[mi][0], new_man)
    outer[mi][0].size = len(new_man)
    normalize(outer, EXEC_OUTER)
    out = gz(dump(outer))
    with open(dst, 'wb') as f:
        f.write(out)
    print('wrote', dst, len(out), 'bytes; sha256', hashlib.sha256(out).hexdigest())


if __name__ == '__main__':
    if len(sys.argv) != 3:
        raise SystemExit('usage: normalize_fpk_modes.py SRC.fpk DST.fpk')
    main(sys.argv[1], sys.argv[2])
