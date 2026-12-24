"""Stage tested CI artifacts for review without creating a tag or publishing."""
import argparse
import hashlib
import json
from pathlib import Path
import plistlib
import shutil
import subprocess
import tomllib
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parents[1]
WINDOWS_FILES = ('TokenRail.exe', 'Install.cmd', 'README.md', 'LICENSE')


def require(ok, message):
    if not ok:
        raise ValueError(message)


def assemble(source, target):
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['package']['version']
    target.mkdir(parents=True, exist_ok=True)
    require(not any(target.iterdir()), 'Choose an empty output directory')
    mac = source / 'TokenRail-universal' / 'TokenRail-macOS.zip'
    with ZipFile(mac) as archive:
        app = 'TokenRail.app/Contents/'
        info = plistlib.loads(archive.read(app + 'Info.plist'))
        require(info['CFBundleShortVersionString'] == version, 'Wrong Mac version')
        require(archive.getinfo(app + 'MacOS/tokenrail').file_size, 'Empty Mac executable')
        require(archive.testzip() is None, 'Damaged Mac ZIP')
    files = [mac]
    for arch in ('amd64', 'arm64'):
        name = f'TokenRail-ubuntu-{arch}'
        deb = source / name / (name + '.deb')
        for key, wanted in [('Package', 'tokenrail'), ('Architecture', arch), ('Version', version)]:
            field = subprocess.check_output(['dpkg-deb', '-f', deb, key], text=True).strip()
            require(field == wanted, f'{name} {key} should be {wanted}, got {field}')
        files.append(deb)

    for arch, machine in [('x64', 0x8664), ('arm64', 0xaa64)]:
        folder = source / f'TokenRail-windows-{arch}'
        with (folder / 'TokenRail.exe').open('rb') as stream:
            require(stream.read(2) == b'MZ', 'Missing Windows executable header')
            stream.seek(60)
            offset = int.from_bytes(stream.read(4), 'little')
            stream.seek(offset)
            require(stream.read(6) == b'PE\0\0' + machine.to_bytes(2, 'little'),
                    f'Windows executable does not match {arch}')
        zip_path = target / (folder.name + '.zip')
        with ZipFile(zip_path, 'w', ZIP_DEFLATED) as archive:
            for name in WINDOWS_FILES:
                require((folder / name).stat().st_size, f'Empty Windows file {name}')
                archive.write(folder / name, name)
        with ZipFile(zip_path) as archive:
            require(archive.testzip() is None, f'Damaged {arch} ZIP')
        files.append(zip_path)

    packages = []
    for path in files:
        if path.parent != target:
            shutil.copyfile(path, target / path.name)
        with (target / path.name).open('rb') as stream:
            digest = hashlib.file_digest(stream, 'sha256').hexdigest()
        # Existing Mac installers only download the Mac archive and SHA256SUMS.
        checksum = 'SHA256SUMS' if path == mac else path.name + '.sha256'
        (target / checksum).write_text(f'{digest}  {path.name}\n')
        packages.append(dict(name=path.name, bytes=path.stat().st_size, sha256=digest,
                             preview=path.name.startswith('TokenRail-windows-')))
    manifest = dict(source_version=version, commit=subprocess.check_output(
        ['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip(), packages=packages)
    (target / 'packages.json').write_text(json.dumps(manifest, indent=2) + '\n')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('artifacts', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    assemble(args.artifacts, args.output)
