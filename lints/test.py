#!/usr/bin/env python3
"""Exercise the opt-in CLI with real compilers; requires explicit setup in README.md."""
from __future__ import annotations

import argparse
import json
import os
import re
import shlex
import shutil
import subprocess
import tempfile
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--cli", type=Path, required=True)
parser.add_argument("--library", type=Path, required=True)
args = parser.parse_args()
cli, library = args.cli.resolve(), args.library.resolve()
lints = Path(__file__).resolve().parent
fixture = lints / "fixtures"
rules = {
    "blocking": "adamantium_blocking_in_async",
    "actor-blocking": "adamantium_blocking_in_actor",
    "nested": "adamantium_nested_actor_access",
    "limit": "adamantium_nested_limit",
    "race": "adamantium_race_with_timer",
}


def read_pin(filename: str, key: str) -> str:
    """Read a quoted assignment in the format used by the native workflow."""
    pattern = rf"""^\s*{key}\s*=\s*(["'])([^"']+)\1\s*(?:#.*)?$"""
    matches = re.findall(pattern, (lints / filename).read_text(), re.MULTILINE)
    assert len(matches) == 1, f"expected one {key} pin in lints/{filename}"
    return matches[0][1]


def read_toolchain(field: str, path: Path | None = None) -> str:
    """Read a setting from lints/rust-toolchain.toml via the shared shell parser."""
    command = [str(lints / "toolchain.sh"), field]
    if path is not None:
        command.append(str(path))
    return subprocess.check_output(command, text=True).strip()


def check_toolchain_reader() -> None:
    """Verify the shared shell parser handles valid forms and fails closed on invalid input."""
    tool = str(lints / "toolchain.sh")

    def run(field: str, path: Path) -> subprocess.CompletedProcess[str]:
        return subprocess.run([tool, field, str(path)], check=False, capture_output=True, text=True)

    with tempfile.TemporaryDirectory(prefix="adamantium-toolchain-") as temporary:
        root = Path(temporary)
        valid = root / "valid.toml"
        valid.write_text(
            "[toolchain]\n"
            "  channel = 'nightly-2026-08-20' # comment\n"
            "components = ['rustc-dev', \"llvm-tools-preview\", \"rustfmt\",] # [note]\n"
        )
        no_newline = root / "no-newline.toml"
        no_newline.write_text(
            '[toolchain]\nchannel = "nightly-2026-08-20"\ncomponents = ["rustc-dev"]'
        )
        for sample, expected_components in (
            (valid, "rustc-dev,llvm-tools-preview,rustfmt"),
            (no_newline, "rustc-dev"),
        ):
            for field, expected in (("channel", "nightly-2026-08-20"), ("components", expected_components)):
                result = run(field, sample)
                assert result.returncode == 0 and result.stdout.strip() == expected, result

        invalid_cases = (
            ("channel", "[toolchain]\n"),
            ("channel", 'channel = ""\n'),
            ("channel", 'channel = "-nightly"\n'),
            ("channel", 'channel = "nightly 2026"\n'),
            ("channel", 'channel = "nightly-2026-08-20"\nchannel = ""\n'),
            ("channel", 'channel = "nightly-1"\nchannel = "nightly-2"\n'),
            ("components", "[toolchain]\n"),
            ("components", "components = []\n"),
            ("components", 'components = ["rustc-dev", ,]\n'),
            ("components", 'components = ["rustc-dev" "rustfmt"]\n'),
            ("components", 'components = ["-bad"]\n'),
            ("components", 'components = ["rustc dev"]\n'),
            ("components", "components = ['rustc-dev\"]\n"),
            ("components", 'components = ["a"]\ncomponents = ["b"]\n'),
        )
        for index, (field, content) in enumerate(invalid_cases):
            sample = root / f"invalid-{index}.toml"
            sample.write_text(content)
            result = run(field, sample)
            assert result.returncode != 0 and not result.stdout, (field, content, result)

        assert run("channel", root / "missing.toml").returncode != 0
        assert subprocess.run([tool, "unknown", str(valid)], check=False, capture_output=True).returncode != 0


def check_readme_pins() -> None:
    """Check the setup instructions and library filenames against the build pins."""
    channel = read_toolchain("channel")
    components = read_toolchain("components")
    version = re.fullmatch(r"=(\d+\.\d+\.\d+)", read_pin("Cargo.toml", "dylint_linting"))
    assert version, "expected an exact Dylint pin in lints/Cargo.toml"
    dylint = version[1]
    readme = (lints / "README.md").read_text()
    for name, pattern, pin in (
        ("rustup", r"\brustup toolchain install\s+(\S+)", channel),
        ("components", r"--component\s+(\S+)", components),
        ("toolchain", r"\b(nightly-\d+-\d+-\d+)\b", channel),
        ("cargo-dylint", r"\bcargo-dylint\s+(\d[\w.+-]*\b)", dylint),
        ("cargo install", r"--version\s+(\S+)\s+cargo-dylint\b", dylint),
    ):
        matches = list(re.finditer(pattern, readme))
        assert matches, f"lints/README.md: missing {name} version"
        for match in matches:
            line = readme.count("\n", 0, match.start(1)) + 1
            assert match[1] == pin, f"lints/README.md:{line}: expected {pin}, found {match[1]}"


def check(root, *extra, expected=1, lib=library, env=None, options=()):
    command = [str(cli), "check", str(root), "--format", "json"]
    command += list(options)
    if lib is not None:
        command += ["--dylint-library", str(lib)]
    command += ["--", "--locked", *extra]
    result = subprocess.run(command, check=False, capture_output=True, text=True, env=env)
    assert result.returncode == expected, (command, result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert report["schema_version"] == 3, report
    assert report["status"] == {0: "clean", 1: "findings", 2: "error"}[expected], report
    if expected != 2:
        assert not report["errors"], report
    return report


def diagnostics(report):
    return sorted((f["rule"], f["file"], f["line"]) for f in report["findings"] if f["rule"] in rules.values())


def marked(root, extra=False, member=True, targets=True):
    expected = []
    for file in ["src/lib.rs"] + (["member/src/lib.rs"] if member else []) + (["tests/selection.rs"] if targets else []):
        for number, line in enumerate((root / file).read_text().splitlines(), 1):
            marker = line.rsplit("// ", 1)[-1]
            if marker in rules or (extra and marker == "feature-blocking"):
                expected.append((rules.get(marker, rules["blocking"]), file, number))
    return sorted(expected)


check_toolchain_reader()
check_readme_pins()

# Use copies: compile-error and skip-list cases must not mutate checked-in fixtures.
with tempfile.TemporaryDirectory(prefix="adamantium-lints-") as temporary:
    root = Path(temporary) / "consumer"
    shutil.copytree(fixture, root)
    manifest = root / "Cargo.toml"
    original = manifest.read_text().replace('path = "../.."', f'path = "{fixture.parent.parent}"')
    manifest.write_text(original)
    report = check(root)
    assert diagnostics(report) == marked(root), (diagnostics(report), marked(root))
    assert diagnostics(check(root)) == diagnostics(report), "warm diagnostics differ"
    baseline = root / "baseline.json"
    baseline.write_text(json.dumps(report))
    known = check(root, expected=0, options=("--baseline", str(baseline)))
    assert not known["findings"] and known["baseline_unmatched"] == 0, known
    nested = len([x for x in marked(root) if x[0] == rules["nested"]])
    assert known["baselined"][rules["nested"]] == nested, known
    assert diagnostics(check(root, options=("--strict",))) == marked(root)
    sarif = subprocess.run(
        [str(cli), "check", str(root), "--format", "sarif", "--dylint-library", str(library), "--", "--locked"],
        check=False, capture_output=True, text=True,
    )
    assert sarif.returncode == 1, sarif.stderr
    results = json.loads(sarif.stdout)["runs"][0]["results"]
    assert sum(r["ruleId"] == rules["nested"] for r in results) == nested, results
    assert diagnostics(check(root, "--features", "extra")) == marked(root, extra=True)
    assert diagnostics(check(root, "-plint-consumer", "--lib")) == marked(root, member=False, targets=False)
    member = check(root, "--package=lint-member", "--lib")
    assert diagnostics(member) == [(rules["blocking"], "member/src/lib.rs", 2)], member
    assert diagnostics(check(root, "--package=lint-consumer", "--bin=lint-consumer")) == marked(root, member=False, targets=False), "--bin checked extra targets"
    assert not diagnostics(check(root, lib=None)), "ordinary check loaded experimental lints"

    manifest.write_text(original + '\n[workspace.metadata.adamantium]\nskip = ["member/", "tests/"]\nallow = ["adamantium_blocking_in_async", "adamantium_blocking_in_actor", "adamantium_nested_limit", "adamantium_race_with_timer"]\n[workspace.metadata.adamantium.exceptions]\nadamantium_nested_actor_access = ["src/"]\n')
    skipped = check(root)
    assert not diagnostics(skipped), skipped
    assert skipped["skipped"][rules["blocking"]] == len([x for x in marked(root) if x[0] == rules["blocking"]]), skipped
    assert skipped["skipped"][rules["actor-blocking"]] == len([x for x in marked(root) if x[0] == rules["actor-blocking"]]), skipped
    assert skipped["skipped"][rules["nested"]] == len([x for x in marked(root) if x[0] == rules["nested"]]), skipped
    assert skipped["skipped"][rules["race"]] == len([x for x in marked(root) if x[0] == rules["race"]]), skipped
    assert skipped["skipped"][rules["limit"]] == len([x for x in marked(root) if x[0] == rules["limit"]]), skipped
    manifest.write_text(original)

    missing = check(root, expected=2, lib=root / "missing.dylib")
    assert missing["errors"], missing
    corrupt = root / library.name
    corrupt.write_text("not a shared library\n")
    assert check(root, expected=2, lib=corrupt)["errors"]

    # Real findings must not mask an unavailable driver or a failed compilation.
    cargo = shutil.which("cargo")
    assert cargo is not None, "cargo must be on PATH for the missing-driver test"
    shim = root / "cargo-without-dylint"
    shim.write_text('#!/bin/sh\nif [ "$1" = dylint ]; then echo "dylint unavailable" >&2; exit 127; fi\nexec ' + shlex.quote(cargo) + ' "$@"\n')
    shim.chmod(0o755)
    env = dict(os.environ, CARGO=str(shim))
    failed = check(root, expected=2, env=env)
    assert "dylint unavailable" in str(failed["errors"]), failed
    with (root / "src/lib.rs").open("a") as source:
        source.write('\nfn broken() { unresolved_symbol(); }\n')
    failed = check(root, expected=2)
    assert failed["errors"], failed

print("experimental lint fixtures and CLI contract: passed")
