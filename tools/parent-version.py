#!/usr/bin/env python3
"""Checks the crates that rebuild a Python library, their parent (ADR 0008).

A workspace crate with a `[package.metadata.parent]` table in its Cargo.toml tracks a parent. The
table names the parent and the version the crate is synced to; the crate's PARENT.md lists what
was taken over, among it the parent's tests that were ported.

  (no option)   the table names the parent completely, the crate has a PARENT.md that names the
                synced version, and every test PARENT.md lists under "Ported tests" has a Rust
                test in the crate with the doc comment
                    /// Ported from <package> <version>, tests/<file>::<test>
  --latest      instead fail when the parent has a newer release than the synced version
  --warning     with --latest: report a newer release as a warning and succeed (pull requests)

In GitHub Actions a failure is also written as an error annotation (a warning with --warning) and
to the job summary.

:copyright: (c) 2026 by Unfolded Circle ApS.
:license: MPL-2.0, see LICENSE for more details.
"""
import argparse
import glob
import json
import os
import re
import subprocess
import sys
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

SKILL = '.agents/skills/parent-sync/SKILL.md'
INDEXES = {'pypi': 'https://pypi.org/pypi/{package}/json'}
FIELDS = {
    'package': (re.compile(r'^[A-Za-z0-9][A-Za-z0-9._-]*$'), 'the package name in the index'),
    'index': (re.compile('^(' + '|'.join(INDEXES) + ')$'), 'one of: ' + ', '.join(INDEXES)),
    'repository': (re.compile(r'^https://\S+$'), 'an https URL'),
    'license': (re.compile(r'^\S.*$'), 'an SPDX licence expression'),
    'version': (re.compile(r'^\d+\.\d+\.\d+$'), 'a version such as 0.3.3'),
    'commit': (re.compile(r'^[0-9a-f]{7,40}$'), 'the commit of that version, 7 to 40 hex digits'),
}
PORTED_SECTION = '## Ported tests'
PORTED_ROW = re.compile(r'^\|\s*`(tests/[^`\s]+\.py::test_\w+)`\s*\|')
PORTED_COMMENT = re.compile(r'^\s*///\s*Ported from (\S+) (\S+), (tests/\S+\.py::\w+)\s*$')
TEST_ATTRIBUTE = re.compile(r'^\s*#\[(\w+::)*test\b')


def crates():
    """(directory, parent table) of every workspace crate that has a parent."""
    members = tomllib.loads(Path('Cargo.toml').read_text(encoding='utf-8'))['workspace']['members']
    found = []
    for pattern in members:
        for directory in sorted(glob.glob(pattern)):
            manifest = Path(directory) / 'Cargo.toml'
            if not manifest.is_file():
                continue
            package = tomllib.loads(manifest.read_text(encoding='utf-8')).get('package', {})
            parent = package.get('metadata', {}).get('parent')
            if parent is not None:
                found.append((Path(directory), parent))
    return found


def escape(text, also=''):
    """Escapes a value of a workflow command; `also` the characters a property must escape too."""
    for c in '%\r\n' + also:
        text = text.replace(c, f'%{ord(c):02X}')
    return text


def report(level, title, text):
    """Prints a problem; in GitHub Actions also as an annotation and to the job summary."""
    print(f'{level.upper()}: {title}\n\n{text}', file=sys.stderr)
    if os.environ.get('GITHUB_ACTIONS') == 'true':
        print(f'::{level} title={escape(title, ",:")}::{escape(text.splitlines()[0])}')
        summary = os.environ.get('GITHUB_STEP_SUMMARY')
        if summary:
            with open(summary, 'a', encoding='utf-8') as f:
                f.write(f'## {title}\n\n{text}\n')


def field_problems(directory, parent):
    problems = []
    for name, (pattern, meaning) in FIELDS.items():
        value = parent.get(name)
        if not isinstance(value, str) or not pattern.match(value):
            problems.append(f'- `{name}` is {"missing" if value is None else f"`{value}`"}; expected {meaning}')
    for name in sorted(set(parent) - set(FIELDS)):
        problems.append(f'- `{name}` is not a known field; known are: {", ".join(FIELDS)}')
    if problems:
        problems.insert(0, f'`[package.metadata.parent]` in `{directory}/Cargo.toml`:')
    return problems


def ported_tests(text):
    """The parent tests listed in the table under "## Ported tests" of PARENT.md."""
    tests = []
    in_section = False
    for line in text.splitlines():
        if line.startswith('## '):
            in_section = line.strip() == PORTED_SECTION
        elif in_section and (m := PORTED_ROW.match(line)):
            tests.append(m.group(1))
    return tests


def ported_comments(directory):
    """{(package, version, test): [(file, line, on a test)]} of every `Ported from` doc comment."""
    found = {}
    for path in sorted(directory.rglob('*.rs')):
        lines = path.read_text(encoding='utf-8').splitlines()
        for number, line in enumerate(lines):
            m = PORTED_COMMENT.match(line)
            if not m:
                continue
            on_test = False
            for following in lines[number + 1:]:
                if TEST_ATTRIBUTE.match(following):
                    on_test = True
                if re.search(r'\bfn\s', following) or not following.strip():
                    break
            found.setdefault(m.groups(), []).append((path, number + 1, on_test))
    return found


def check_crate(directory, parent):
    """The problems of one crate, as Markdown lines; empty if there are none."""
    problems = field_problems(directory, parent)
    if problems:
        return problems
    package, version = parent['package'], parent['version']
    parent_md = directory / 'PARENT.md'
    if not parent_md.is_file():
        return [f'`{parent_md}` is missing. It records what was taken over from {package} (ADR 0008).']
    text = parent_md.read_text(encoding='utf-8')
    for name in ('version', 'commit'):
        if parent[name] not in text:
            problems.append(f'- `{parent_md}` does not name the synced {name} `{parent[name]}` of `Cargo.toml`.')
    listed = ported_tests(text)
    if not listed:
        problems.append(f'- `{parent_md}` lists no test in a table under "{PORTED_SECTION}".')

    comments = ported_comments(directory)
    missing = [t for t in listed if not any(on_test for *_, on_test in comments.get((package, version, t), []))]
    if missing:
        problems.append(f'- {len(missing)} of {len(listed)} ported tests have no Rust test with the doc comment\n'
                        f'  `/// Ported from {package} {version}, <test>` in `{directory}`:')
        problems.extend(f'  - `{t}`' for t in missing)
    stray = []
    for (p, v, t), places in comments.items():
        for path, number, on_test in places:
            if (p, v) != (package, version):
                stray.append((path, number, f'names {p} {v}; the crate is synced to {package} {version}'))
            elif t not in listed:
                stray.append((path, number, f'names `{t}`, which `{parent_md}` does not list as ported'))
            elif not on_test:
                stray.append((path, number, 'is not the doc comment of a test'))
    if stray:
        problems.append('- `Ported from` doc comments that match no ported test:')
        problems.extend(f'  - `{path}:{number}` {why}' for path, number, why in sorted(stray))
    return problems


def check_manifests(found):
    failed = False
    for directory, parent in found:
        problems = check_crate(directory, parent)
        name = f'{parent.get("package")} {parent.get("version")}'
        if problems:
            failed = True
            report('error', f'The parent record of {directory} is not consistent',
                   '\n'.join(problems) + '\n\nSee ADR 0008 and design D12 to D15 of the change `protocol-crate`.\n')
        else:
            print(f'{directory}: synced to {name}; every ported test of PARENT.md is found.')
    if failed:
        sys.exit(1)


def as_tuple(version):
    m = re.match(r'^\d+(\.\d+)*', version)
    return tuple(int(x) for x in m.group(0).split('.')) if m else ()


def check_latest(found, level):
    failed = False
    for directory, parent in found:
        package, version, index = parent.get('package'), parent.get('version'), parent.get('index')
        if index not in INDEXES or not package or not version:
            report(level, f'The parent of {directory} cannot be looked up',
                   'Run `python3 tools/parent-version.py` without an option to see what is missing.\n')
            failed = True
            continue
        url = INDEXES[index].format(package=package)
        try:
            with urllib.request.urlopen(url, timeout=30) as response:
                latest = json.load(response)['info']['version']
        except (urllib.error.URLError, TimeoutError, KeyError, ValueError) as e:
            report(level, f'The latest release of {package} cannot be read', f'{url}: {e}\n')
            failed = True
            continue
        if as_tuple(latest) <= as_tuple(version):
            print(f'{directory}: synced to {package} {version}, the latest release.')
            continue
        failed = True
        report(level, f'{package} {latest} is released, {directory} is synced to {version}',
               f'The parent of `{directory}` has a newer release. Nothing changes until it is checked; to do so:\n\n'
               f'1. Run the agent skill `parent-sync` (`{SKILL}`) for {package} {version} to {latest}.\n'
               f'   It reads the changelog and the diff ({parent.get("repository")}), sorts each change and\n'
               f'   proposes an issue or an OpenSpec change for each relevant one.\n'
               f'2. A maintainer reviews the result.\n'
               f'3. A pull request sets `version` and `commit` in `[package.metadata.parent]` of\n'
               f'   `{directory}/Cargo.toml`, updates `{directory}/PARENT.md` and the `Ported from` doc\n'
               f'   comments, and passes `python3 tools/parent-version.py`.\n\n'
               f'This check runs once a week and fails until the release is checked.\n')
    if failed and level == 'error':
        sys.exit(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--latest', action='store_true', help='compare with the latest release of each parent')
    parser.add_argument('--warning', action='store_true', help='with --latest: warn about a newer release, never fail')
    args = parser.parse_args()
    if args.warning and not args.latest:
        parser.error('--warning only applies to --latest')
    os.chdir(subprocess.run(['git', 'rev-parse', '--show-toplevel'], capture_output=True, text=True,
                            check=True).stdout.strip())
    found = crates()
    if not found:
        print('No crate has a [package.metadata.parent] table.')
        return
    if args.latest:
        check_latest(found, 'warning' if args.warning else 'error')
    else:
        check_manifests(found)


if __name__ == '__main__':
    main()
