#!/usr/bin/env python3
"""Static verifier for a MoDL fnOS .fpk produced by fnpack + normalize_fpk_modes.py.

Checks (no fnOS needed):
  * outer/inner tar members, no path traversal, no unexpected file types
  * manifest checksum == md5(app.tgz), platform x86/arm, service_port=16800
  * expected files exist (all 9 cmd/*, wizard/install, web/index.html, LICENSE,
    aria2/COPYING, server/README.md, both binaries)
  * modes: outer cmd/* 0755; inner binaries 0755; other files 0644; dirs 0755
  * ELF e_machine matches platform (x86_64=62, aarch64=183)
  * install_init guard: no non-comment mkdir line (fnOS creates app dirs later)
  * optional --build-sha: byte string must be embedded in modl-server
  * web/index.html references a /js/app.*.js that exists in app.tgz

Usage: python packaging/tools/verify_fpk.py packaging/fnos/modl.fpk --build-sha 442d365
"""
import argparse, gzip, hashlib, io, re, struct, sys, tarfile

CMD_NAMES = [
    'main', 'install_init', 'install_callback', 'upgrade_init',
    'upgrade_callback', 'uninstall_init', 'uninstall_callback',
    'config_init', 'config_callback',
]
EXEC_INNER = {"server/modl-server", "aria2/aria2-next"}


def load(raw):
    if raw[:2] == b'\x1f\x8b':
        raw = gzip.decompress(raw)
    with tarfile.open(fileobj=io.BytesIO(raw), mode='r:') as t:
        entries = []
        for m in t.getmembers():
            name = m.name.rstrip('/')
            if name.startswith('/') or '..' in name.split('/'):
                raise SystemExit('unsafe tar member: ' + m.name)
            data = t.extractfile(m).read() if m.isfile() else None
            entries.append((m, data))
        return entries


def must(cond, message):
    if not cond:
        raise SystemExit('FAIL: ' + message)


def elf_machine(data, label):
    must(data[:4] == b'\x7fELF', label + ' is not ELF')
    must(data[5:6] == b'\x01', label + ' is not little-endian ELF')
    return struct.unpack_from("<H", data, 18)[0]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('fpk')
    ap.add_argument('--build-sha', default=None)
    args = ap.parse_args()
    raw = open(args.fpk, 'rb').read()
    outer = load(raw)
    must(len(outer) > 2 and outer[0][0].name == 'app.tgz', 'first member must be app.tgz')
    names = {m.name.rstrip("/"): (m, d) for m, d in outer}
    for n in ['manifest', 'manifest', 'ICON.PNG', 'ICON_256.PNG', 'config/privilege',
              'config/resource', 'wizard/install'] + ['cmd/' + c for c in CMD_NAMES]:
        must(n in names, 'missing outer member ' + n)
    for m, _ in outer:
        if m.isdir():
            must(m.mode == 0o755, 'outer dir mode %o: %s' % (m.mode, m.name))
        elif m.isfile():
            want = 0o755 if m.name.startswith('cmd/') else 0o644
            must(m.mode == want, 'outer file mode %o != %o: %s' % (m.mode, want, m.name))
        else:
            must(False, 'unexpected outer member type: ' + m.name)
    man = names['manifest'][1].decode('utf-8')
    mm = re.search(r'(?m)^checksum\s*=\s*([0-9a-fA-F]{32})\s*$', man)
    must(mm is not None, 'manifest has no checksum')
    app = names['app.tgz'][1]
    must(mm.group(1).lower() == hashlib.md5(app).hexdigest(), 'manifest checksum != md5(app.tgz)')
    plat = re.search(r'(?m)^platform\s*=\s*([a-z0-9]+)\s*$', man)
    must(plat is not None and plat.group(1) in ('x86', 'arm'), 'manifest.platform not x86/arm')
    must(re.search(r'(?m)^service_port\s*=\s*16800\s*$', man), 'service_port is not 16800')
    inner = load(app)
    inm = {m.name.rstrip("/"): (m, d) for m, d in inner}
    for n in ['server/modl-server', 'aria2/aria2-next', 'web/index.html', 'LICENSE',
              'aria2/COPYING', 'server/README.md']:
        must(n in inm, 'missing app member ' + n)
    for m, _ in inner:
        if m.isdir():
            must(m.mode == 0o755, 'inner dir mode %o: %s' % (m.mode, m.name))
        elif m.isfile():
            want = 0o755 if m.name in EXEC_INNER else 0o644
            must(m.mode == want, 'inner file mode %o != %o: %s' % (m.mode, want, m.name))
        else:
            must(False, 'unexpected inner member type: ' + m.name)
    arch = {"x86": 62, "arm": 183}[plat.group(1)]
    got = elf_machine(inm['server/modl-server'][1], 'modl-server')
    must(got == arch, 'modl-server e_machine %d != %d' % (got, arch))
    got = elf_machine(inm['aria2/aria2-next'][1], 'aria2-next')
    must(got == arch, 'aria2-next e_machine %d != %d' % (got, arch))
    init = names['cmd/install_init'][1].decode('utf-8')
    for line in init.splitlines():
        code_line = line.split('#', 1)[0].strip()
        must('mkdir' not in code_line, 'install_init must not mkdir before fnOS creates app dirs')
    if args.build_sha:
        must(args.build_sha.encode() in inm['server/modl-server'][1],
             'build sha %s not embedded in modl-server' % args.build_sha)
    idx = inm['web/index.html'][1].decode('utf-8')
    appref = re.search(r'/js/(app\.[0-9a-f]+\.js)', idx)
    must(appref is not None, 'web/index.html has no /js/app.*.js reference')
    must(('web/js/' + appref.group(1)) in inm, 'referenced web app chunk missing')
    print('OK %s: platform=%s members=%d/%d fpk_sha256=%s' % (
        args.fpk, plat.group(1), len(outer), len(inner), hashlib.sha256(raw).hexdigest()))


if __name__ == '__main__':
    main()
