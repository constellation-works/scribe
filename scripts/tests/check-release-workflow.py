#!/usr/bin/env python3
"""Verify .github/workflows/release.yml and release-note extraction (STD-16 R2-R7, STD-05 R1)."""

import fnmatch
import hashlib
import importlib.util
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import textwrap
from typing import NamedTuple
import unittest

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW_PATH = ROOT / ".github/workflows/release.yml"
EXTRACTOR_PATH = ROOT / "scripts/extract-release-note.py"
README_PATH = ROOT / "README.md"
INSTALL_SH_PATH = ROOT / "install.sh"
NPM_INSTALLER_PATH = ROOT / "npm/scripts/install-binary.js"
NPM_SIGNING_PUB_PATH = ROOT / "npm/scripts/release-signing.pub"
SIGNING_PUB_PATH = ROOT / "release-signing.pub"
UPDATE_FLOW_PATH = ROOT / "crates/scribe-core/src/app/update/flow.rs"
UPDATE_CHILD_PATH = ROOT / "crates/scribe-core/src/app/update/child.rs"
EXPECTED_TARGETS = (
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
)
EXPECTED_PULL_REQUEST_PATHS = (
    ".github/workflows/release.yml",
    "install.sh",
    "scripts/test-install.sh",
    "scripts/check-release-version.py",
    "scripts/extract-release-note.py",
    "scripts/tests/check-release-workflow.py",
    "release-signing.pub",
)
ORDINARY_PULL_REQUEST_PATHS = (
    "Cargo.toml",
    "Cargo.lock",
    "crates/scribe/src/main.rs",
    "skills/scribe/SKILL.md",
    "plugin/codex/plugin.json",
    "scripts/session-id-outcomes.json",
    "README.md",
)


def extract_block(text, start_pattern, end_pattern=None):
    """Return lines from the first line matching start_pattern until end_pattern."""
    lines = text.splitlines()
    start_index = None
    for index, line in enumerate(lines):
        if re.match(start_pattern, line):
            start_index = index
            break
    if start_index is None:
        raise AssertionError(f"missing block matching {start_pattern!r}")
    end_index = len(lines)
    if end_pattern is not None:
        for index in range(start_index + 1, len(lines)):
            if re.match(end_pattern, lines[index]):
                end_index = index
                break
    return "\n".join(lines[start_index:end_index])


def extract_mapping_child(text, parent_key, child_key):
    """Return one child mapping from a top-level mapping, scoped by indentation."""
    lines = text.splitlines()
    parent_pattern = re.compile(rf"^{re.escape(parent_key)}:\s*(?:#.*)?$")
    parent_indexes = [index for index, line in enumerate(lines) if parent_pattern.match(line)]
    if len(parent_indexes) != 1:
        raise AssertionError(
            f"expected one top-level {parent_key!r} mapping, found {len(parent_indexes)}"
        )

    parent_start = parent_indexes[0]
    top_level_key = re.compile(r"^[^\s#][^:]*:\s*.*$")
    parent_end = next(
        (
            index
            for index in range(parent_start + 1, len(lines))
            if top_level_key.match(lines[index])
        ),
        len(lines),
    )
    child_pattern = re.compile(rf"^  {re.escape(child_key)}:\s*(?:#.*)?$")
    child_indexes = [
        index for index in range(parent_start + 1, parent_end) if child_pattern.match(lines[index])
    ]
    if len(child_indexes) != 1:
        raise AssertionError(
            f"expected one {child_key!r} mapping under {parent_key!r}, found {len(child_indexes)}"
        )

    child_start = child_indexes[0]
    sibling_key = re.compile(r"^  [A-Za-z_][A-Za-z0-9_-]*:\s*(?:#.*)?$")
    child_end = next(
        (index for index in range(child_start + 1, parent_end) if sibling_key.match(lines[index])),
        parent_end,
    )
    return "\n".join(lines[child_start:child_end])


ANCESTRY_STEP = "Require the tagged commit on agent-main or main"


def extract_publish_steps(workflow_text):
    """Return (header, script) for each named run step of the publish job, in order."""
    publish = extract_block(workflow_text, r"^  publish:\s*$")
    steps = re.split(r"^      - ", publish, flags=re.MULTILINE)[1:]
    phases = []
    for step in steps:
        if not step.startswith("name: "):
            continue
        header, body = step.split("        run: |\n", 1)
        phases.append((header, textwrap.dedent(body)))
    return phases


def extract_ancestry_script(workflow_text):
    """Return the publish job's tagged-commit ancestry gate."""
    matches = [
        script
        for header, script in extract_publish_steps(workflow_text)
        if header.startswith(f"name: {ANCESTRY_STEP}\n")
    ]
    if len(matches) != 1:
        raise AssertionError(f"expected one {ANCESTRY_STEP!r} step, found {len(matches)}")
    return matches[0]


def extract_publish_script(workflow_text):
    """Run the three release phases in independent shells, as Actions does."""
    return [
        (header, script)
        for header, script in extract_publish_steps(workflow_text)
        if not header.startswith(f"name: {ANCESTRY_STEP}\n")
    ]


def parse_yaml_scalar(text):
    """Return the value of one sequence item; refuse any form this guard does not read."""
    text = text.strip()
    single = re.match(r"^'((?:[^']|'')*)'(?:\s+#.*)?$", text)
    if single:
        return single.group(1).replace("''", "'")
    double = re.match(r'^"([^"\\]*)"(?:\s+#.*)?$', text)
    if double:
        return double.group(1)
    plain = re.match(r"^([^\s'\"#\[\]{}&*!|>%@`,?:-][^\s#]*)(?:\s+#.*)?$", text)
    if plain:
        return plain.group(1)
    raise AssertionError(f"unreadable pull_request paths scalar: {text!r}")


def pull_request_paths(workflow_text):
    """Return the items of the pull_request `paths:` sequence, in file order.

    Every line of the sequence must be an item this guard reads; an unreadable
    line fails instead of being skipped, so no valid entry can go unchecked.
    """
    block = extract_mapping_child(workflow_text, "on", "pull_request")
    lines = block.splitlines()
    key_indexes = [
        index for index, line in enumerate(lines) if re.match(r"^\s*paths:\s*(?:#.*)?$", line)
    ]
    if len(key_indexes) != 1:
        raise AssertionError(f"expected one pull_request paths key, found {len(key_indexes)}")
    key_index = key_indexes[0]
    key_indent = len(lines[key_index]) - len(lines[key_index].lstrip(" "))
    paths = []
    for line in lines[key_index + 1 :]:
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        indent = len(line) - len(line.lstrip(" "))
        if indent < key_indent or (indent == key_indent and not stripped.startswith("-")):
            break
        item = re.match(r"^\s*-\s+(.*)$", line)
        if item is None:
            raise AssertionError(f"unreadable pull_request paths entry: {line!r}")
        paths.append(parse_yaml_scalar(item.group(1)))
    if not paths:
        raise AssertionError("pull_request paths sequence is empty")
    return tuple(paths)


def check_pull_request_filter(workflow_text):
    """Raise AssertionError unless pull_request.paths is exactly the pinned allowlist."""
    paths = pull_request_paths(workflow_text)
    if paths != EXPECTED_PULL_REQUEST_PATHS:
        raise AssertionError(
            f"pull_request.paths {paths!r} != pinned {EXPECTED_PULL_REQUEST_PATHS!r}"
        )
    leaked = [
        path
        for path in ORDINARY_PULL_REQUEST_PATHS
        if any(fnmatch.fnmatchcase(path, pattern) for pattern in paths)
    ]
    if leaked:
        raise AssertionError(
            f"ordinary pull request paths must not trigger release binaries: {leaked!r}"
        )


def sha256_hex(content):
    """Return the lowercase SHA-256 hex digest of bytes."""
    return hashlib.sha256(content).hexdigest()


class ExtractReleaseNoteTests(unittest.TestCase):
    """Unit tests for scripts/extract-release-note.py (STD-16 R6)."""

    def run_extractor(self, *args):
        return subprocess.run(
            ["python3", str(EXTRACTOR_PATH), *args],
            cwd=ROOT,
            text=True,
            capture_output=True,
            check=False,
        )

    def test_extracts_dated_and_undated_sections_from_real_changelog(self):
        dated = self.run_extractor("v0.5.0")
        self.assertEqual(dated.returncode, 0, dated.stderr)
        self.assertIn("### Breaking", dated.stdout)
        self.assertIn("### Highlights", dated.stdout)
        self.assertNotIn("## 0.5.0", dated.stdout)
        self.assertNotIn("## 0.4.0", dated.stdout)

        undated = self.run_extractor("0.3.0")
        self.assertEqual(undated.returncode, 0, undated.stderr)
        self.assertIn("First release.", undated.stdout)
        self.assertNotIn("## 0.3.0", undated.stdout)

    def test_refuses_missing_empty_duplicate_and_invalid_versions(self):
        with tempfile.TemporaryDirectory() as tmp:
            changelog = Path(tmp) / "CHANGELOG.md"
            changelog.write_text(
                textwrap.dedent(
                    """\
                    # Changelog

                    ## Unreleased

                    ## 0.9.0 - 2026-12-12

                    ## 0.8.0 - 2026-12-11

                    - First copy.

                    ## 0.8.0 - 2026-12-10

                    - Duplicate copy.
                    """
                ),
                encoding="utf-8",
            )
            for arg in ("v9.9.9", "v0.9.0", "v0.8.0", "not-a-version"):
                result = self.run_extractor(arg, "--changelog", str(changelog))
                self.assertNotEqual(result.returncode, 0, f"expected refusal for {arg}")


class ReleaseWorkflowTests(unittest.TestCase):
    """Static and live-script checks for .github/workflows/release.yml (STD-16 R2-R7)."""

    @classmethod
    def setUpClass(cls):
        cls.workflow = WORKFLOW_PATH.read_text(encoding="utf-8")
        cls.publish_script = extract_publish_script(cls.workflow)

    def test_triggers_permissions_and_publish_gates(self):
        trigger_block = extract_block(self.workflow, r"^on:\s*$", r"^permissions:\s*$")
        self.assertNotIn("branches:", trigger_block, "branch pushes must never trigger release")
        self.assertIn("tags:", trigger_block)
        self.assertIn("'v*'", trigger_block)

        top_permissions = extract_block(self.workflow, r"^permissions:\s*$", r"^concurrency:\s*$")
        self.assertIn("contents: read", top_permissions)
        self.assertNotIn("contents: write", top_permissions)

        build_block = extract_block(self.workflow, r"^  build:\s*$", r"^  publish:\s*$")
        for target in EXPECTED_TARGETS:
            self.assertIn(f"target: {target}", build_block)
        self.assertIn("released_tool_sets_match_tagged_packages", build_block)
        self.assertIn("scripts/check-release-version.py", build_block)
        self.assertIn("scripts/test-install.sh", build_block)

        publish_block = extract_block(self.workflow, r"^  publish:\s*$")
        self.assertIn("needs: build", publish_block)
        self.assertRegex(publish_block, r"(?m)^    environment: release$")
        # The ancestry gate is the first named step: it runs before the job
        # downloads, signs or publishes anything.
        steps = extract_publish_steps(self.workflow)
        self.assertTrue(steps[0][0].startswith(f"name: {ANCESTRY_STEP}\n"))
        self.assertLess(
            publish_block.index(ANCESTRY_STEP),
            publish_block.index("actions/download-artifact@"),
        )
        self.assertIn("contents: write", publish_block)
        self.assertIn("github.ref_type == 'tag'", publish_block)
        self.assertIn("github.event_name == 'push'", publish_block)
        self.assertIn("startsWith(github.ref, 'refs/tags/v')", publish_block)
        self.assertIn("github.repository == 'constellation-works/scribe'", publish_block)
        self.assertIn("scribe-checksums.txt", publish_block)
        self.assertIn("scribe-checksums.txt.sig", publish_block)
        secret = "secrets.SCRIBE_RELEASE_SIGNING_KEY_PEM"
        self.assertEqual(self.workflow.count(secret), 1)
        sign_step = extract_block(
            publish_block, r"^      - name: Sign release checksums$", r"^      - name:"
        )
        self.assertIn(secret, sign_step)
        self.assertIn("openssl dgst -sha256 -sign", publish_block)
        self.assertIn("openssl dgst -sha256 -verify release-signing.pub", publish_block)
        self.assertNotIn("--draft", publish_block)
        self.assertNotIn("--generate-notes", publish_block)
        self.assertNotIn("tomllib", publish_block)
        self.assertIn("--verify-tag", publish_block)
        self.assertIn("--notes-file", publish_block)

    def test_pull_request_filter_excludes_ordinary_code_and_metadata(self):
        check_pull_request_filter(self.workflow)

    def test_pull_request_filter_fails_on_added_plain_or_commented_path(self):
        anchor = "      - 'release-signing.pub'\n"
        self.assertIn(anchor, self.workflow)
        for item in (
            "      - Cargo.toml\n",
            "      - 'Cargo.toml' # ordinary code\n",
            '      - "Cargo.toml"   # ordinary code\n',
        ):
            with self.subTest(item=item):
                mutated = self.workflow.replace(anchor, anchor + item, 1)
                with self.assertRaises(AssertionError):
                    check_pull_request_filter(mutated)

    def test_pull_request_filter_reads_the_on_mapping_after_multiline_run_name(self):
        sample = (
            "run-name: |\n"
            "  pull_request:\n"
            "    paths:\n"
            + "".join(f"      - '{path}'\n" for path in EXPECTED_PULL_REQUEST_PATHS)
            + "  workflow_dispatch:\n"
        )
        mutated = self.workflow.replace(
            "name: release binaries\n",
            "name: release binaries\n" + sample,
            1,
        )
        check_pull_request_filter(mutated)
        anchor = "      - 'release-signing.pub'\n"
        self.assertIn(anchor, mutated)
        anchor_index = mutated.rfind(anchor)
        mutated = (
            mutated[: anchor_index + len(anchor)]
            + "      - Cargo.toml\n"
            + mutated[anchor_index + len(anchor) :]
        )
        with self.assertRaisesRegex(AssertionError, "Cargo.toml"):
            check_pull_request_filter(mutated)

    def test_ancestry_gate_admits_only_commits_on_agent_main_or_main(self):
        script = extract_ancestry_script(self.workflow)
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            env = {
                "PATH": os.environ["PATH"],
                "HOME": str(tmp),
                "GIT_CONFIG_GLOBAL": os.devnull,
                "GIT_CONFIG_NOSYSTEM": "1",
                "GIT_AUTHOR_NAME": "t",
                "GIT_AUTHOR_EMAIL": "t@example.invalid",
                "GIT_COMMITTER_NAME": "t",
                "GIT_COMMITTER_EMAIL": "t@example.invalid",
            }
            origin = tmp / "origin.git"
            work = tmp / "work"

            def git(*args, cwd=work):
                return subprocess.run(
                    ["git", *args], cwd=cwd, env=env, text=True, capture_output=True, check=True
                ).stdout.strip()

            def commit(message):
                git("commit", "--allow-empty", "-q", "-m", message)
                return git("rev-parse", "HEAD")

            git("init", "-q", "--bare", str(origin), cwd=tmp)
            git("init", "-q", str(work), cwd=tmp)
            git("checkout", "-q", "-b", "main")
            base = commit("base")
            git("checkout", "-q", "-b", "agent-main")
            released = commit("released")
            tip = commit("agent-main tip")
            git("checkout", "-q", "main")
            hotfix = commit("hotfix on main")
            git("checkout", "-q", "-b", "elsewhere", base)
            elsewhere = commit("not on agent-main or main")
            git("remote", "add", "origin", str(origin))
            git("push", "-q", "origin", "main", "agent-main", "elsewhere")
            # Actions checks out the tag: start detached with no remote-tracking
            # refs, so the step must fetch both branches itself.
            git("checkout", "-q", "--detach", elsewhere)
            for ref in git("for-each-ref", "--format=%(refname)", "refs/remotes").split():
                git("update-ref", "-d", ref)

            cases = (
                ("agent-main tip", tip, True),
                ("agent-main ancestor", released, True),
                ("main hotfix", hotfix, True),
                ("off both branches", elsewhere, False),
                ("unknown commit", "0" * 40, False),
            )
            for label, sha, admitted in cases:
                with self.subTest(label=label):
                    result = subprocess.run(
                        ["bash", "-c", script],
                        cwd=work,
                        env={**env, "GITHUB_SHA": sha},
                        text=True,
                        capture_output=True,
                        check=False,
                    )
                    self.assertEqual(result.returncode == 0, admitted, result.stderr)
                    if not admitted:
                        self.assertNotIn("is on agent-main", result.stdout)
                        self.assertNotIn("is on main", result.stdout)

    def prepare_fixture(self, tmp_dir, version="0.5.0"):
        root = Path(tmp_dir) / "repo"
        shutil.copytree(ROOT / "scripts", root / "scripts")
        (root / "dist").mkdir(parents=True)
        (root / "install.sh").write_text("#!/bin/sh\necho install\n", encoding="utf-8")
        (root / "Cargo.toml").write_text(
            f'[workspace.package]\nversion = "{version}"\n',
            encoding="utf-8",
        )
        (root / "Cargo.lock").write_text(
            "\n".join(
                f'[[package]]\nname = "{pkg}"\nversion = "{version}"\n'
                for pkg in ("scribe", "scribe-core", "scribe-store", "scribe-tools")
            ),
            encoding="utf-8",
        )
        (root / "npm").mkdir()
        (root / "npm/package.json").write_text(
            f'{{"name": "@orbit-tools/scribe", "version": "{version}"}}\n',
            encoding="utf-8",
        )
        plugin_files = (
            "plugin/antigravity/plugin.json",
            "plugin/claude-code/.claude-plugin/plugin.json",
            "plugin/codex/plugin.json",
        )
        for rel_path in plugin_files:
            dest = root / rel_path
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text(f'{{"name": "scribe", "version": "{version}"}}\n', encoding="utf-8")
        marketplace = root / "plugin/.claude-plugin/marketplace.json"
        marketplace.parent.mkdir(parents=True, exist_ok=True)
        marketplace.write_text(
            f'{{"plugins": [{{"name": "scribe", "version": "{version}"}}]}}\n',
            encoding="utf-8",
        )
        for rel_path in (
            "plugin/.orbit-plugin/plugin.yaml",
            "plugin/orbit-codex/.orbit-plugin/plugin.yaml",
        ):
            dest = root / rel_path
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text(
                f"schemaVersion: 2\nkind: Plugin\nmetadata:\n  name: scribe\n  version: {version}\n",
                encoding="utf-8",
            )
        (root / "CHANGELOG.md").write_text(
            textwrap.dedent(
                f"""\
                # Changelog

                ## Unreleased

                ## {version} - 2026-12-12

                ### Highlights

                - Verified release notes for {version}.
                """
            ),
            encoding="utf-8",
        )
        # A throwaway signing pair: the publish script signs with the
        # private half (passed as the Actions secret) and verifies against
        # the committed public half.
        key_dir = Path(tmp_dir) / "signing"
        key_dir.mkdir()
        private_key = key_dir / "private.pem"
        subprocess.run(
            [
                "openssl",
                "genpkey",
                "-algorithm",
                "RSA",
                "-pkeyopt",
                "rsa_keygen_bits:2048",
                "-out",
                str(private_key),
            ],
            check=True,
            capture_output=True,
        )
        subprocess.run(
            [
                "openssl",
                "pkey",
                "-in",
                str(private_key),
                "-pubout",
                "-out",
                str(root / "release-signing.pub"),
            ],
            check=True,
            capture_output=True,
        )
        self._signing_private = private_key
        for target in EXPECTED_TARGETS:
            payload = f"binary-{target}-{version}\n".encode("utf-8")
            (root / "dist" / f"scribe-{target}").write_bytes(payload)
            (root / "dist" / f"scribe-{target}.sha256").write_text(
                sha256_hex(payload) + "\n",
                encoding="utf-8",
            )

        stub_dir = Path(tmp_dir) / "bin"
        stub_dir.mkdir()
        # Child processes must never inherit even the synthetic signing secret.
        for program in ("python3", "openssl", "sha256sum", "shasum", "npm"):
            executable = shutil.which(program)
            if executable:
                wrapper = stub_dir / program
                wrapper.write_text(
                    '#!/bin/sh\n[ -z "${SCRIBE_RELEASE_SIGNING_KEY_PEM+x}" ] || exit 96\n'
                    f'exec "{executable}" "$@"\n',
                    encoding="utf-8",
                )
                wrapper.chmod(0o700)
        gh_stub = stub_dir / "gh"
        gh_stub.write_text(
            textwrap.dedent(
                """\
                #!/bin/sh
                set -eu
                [ -z "${SCRIBE_RELEASE_SIGNING_KEY_PEM+x}" ] || exit 96
                case "$1 $2" in
                  "api --paginate")
                    printf '%s\n' "${STUB_EXISTING_TAGS:-}"
                    exit "${STUB_LOOKUP_STATUS:-0}"
                    ;;
                  "api repos/constellation-works/scribe/commits/"*)
                    printf '%s\n' "${STUB_TAG_SHA:-deadbeef}"
                    exit "${STUB_COMMIT_STATUS:-0}"
                    ;;
                  "release create")
                    printf '%s\n' "$*" >> "$STUB_WRITES"
                    while [ "$#" -gt 0 ]; do
                      if [ "$1" = "--notes-file" ]; then
                        cp "$2" "$STUB_CAPTURED_NOTES"
                        shift 2
                        continue
                      fi
                      shift
                    done
                    exit 0
                    ;;
                  *)
                    echo "unexpected gh args: $*" >&2
                    exit 99
                    ;;
                esac
                """
            ),
            encoding="utf-8",
        )
        gh_stub.chmod(gh_stub.stat().st_mode | stat.S_IXUSR)
        return root, stub_dir

    def run_publish(
        self, root, stub_dir, tag="v0.5.0", sha="deadbeef", extra_env=None, after_phase=None
    ):
        writes = root.parent / "writes.log"
        notes_out = root.parent / "captured-notes.md"
        for artifact in (writes, notes_out):
            if artifact.exists():
                artifact.unlink()
        env = os.environ.copy()
        env.update(
            {
                "PATH": f"{stub_dir}:{env['PATH']}",
                "npm_config_cache": str(root.parent / "npm-cache"),
                "GH_TOKEN": "stub-token",
                "GITHUB_REPOSITORY": "constellation-works/scribe",
                "GITHUB_REF_NAME": tag,
                "GITHUB_SHA": sha,
                "STUB_WRITES": str(writes),
                "STUB_CAPTURED_NOTES": str(notes_out),
                "STUB_EXISTING_TAGS": "v0.4.0",
                "STUB_LOOKUP_STATUS": "0",
                "STUB_TAG_SHA": sha,
                "STUB_COMMIT_STATUS": "0",
                "SCRIBE_RELEASE_SIGNING_KEY_PEM": self._signing_private.read_text(encoding="utf-8"),
            }
        )
        if extra_env:
            env.update(extra_env)
        key = env.pop("SCRIBE_RELEASE_SIGNING_KEY_PEM")
        token = env.pop("GH_TOKEN")
        env["RUNNER_TEMP"] = str(root.parent)
        self.assertEqual(len(self.publish_script), 3)
        for index, (header, script) in enumerate(self.publish_script):
            phase = env.copy()
            self.assertEqual("SCRIBE_RELEASE_SIGNING_KEY_PEM" in header, index == 1)
            self.assertEqual("GH_TOKEN" in header, index == 2)
            if index == 1:
                phase["SCRIBE_RELEASE_SIGNING_KEY_PEM"] = key
            if index == 2:
                phase["GH_TOKEN"] = token
            result = subprocess.run(
                ["bash", "-c", script],
                cwd=root,
                env=phase,
                text=True,
                capture_output=True,
                check=False,
            )
            if result.returncode:
                break
            if after_phase:
                after_phase(index, root)
        return result, writes, notes_out

    def test_publish_succeeds_with_all_assets_and_compiled_notes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
            result, writes, notes_out = self.run_publish(root, stub_dir, tag="v0.5.0")
            self.assertEqual(result.returncode, 0, result.stderr)
            command = writes.read_text(encoding="utf-8")
            self.assertIn("release create v0.5.0 ", command)
            self.assertIn("--verify-tag", command)
            self.assertIn("--prerelease=false", command)
            self.assertNotIn("--draft", command)
            self.assertIn("install.sh dist/install.sh.sha256", command)
            self.assertIn("dist/scribe-checksums.txt dist/scribe-checksums.txt.sig", command)
            for target in EXPECTED_TARGETS:
                self.assertIn(f"dist/scribe-{target} dist/scribe-{target}.sha256", command)
            checksums = (root / "dist/scribe-checksums.txt").read_text(encoding="utf-8")
            self.assertIn("install.sh", checksums)
            archive = "scribe-npm-0.5.0.tgz"
            self.assertIn("dist/" + archive, command)
            self.assertIn(
                hashlib.sha256((root / "dist" / archive).read_bytes()).hexdigest() + "  " + archive,
                checksums,
            )
            for target in EXPECTED_TARGETS:
                self.assertIn(f"scribe-{target}", checksums)
            self.assertEqual(checksums.splitlines()[-1], "# scribe-release v0.5.0")
            verified = subprocess.run(
                [
                    "openssl",
                    "dgst",
                    "-sha256",
                    "-verify",
                    str(root / "release-signing.pub"),
                    "-signature",
                    str(root / "dist/scribe-checksums.txt.sig"),
                    str(root / "dist/scribe-checksums.txt"),
                ],
                capture_output=True,
                check=False,
            )
            self.assertEqual(verified.returncode, 0, verified.stderr)
            notes = notes_out.read_text(encoding="utf-8")
            self.assertIn("Verified release notes for 0.5.0.", notes)

    def test_publish_marks_prerelease_tags(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, stub_dir = self.prepare_fixture(tmp, version="0.6.0-rc.1")
            result, writes, _ = self.run_publish(root, stub_dir, tag="v0.6.0-rc.1")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("--prerelease=true", writes.read_text(encoding="utf-8"))

    def test_publish_refuses_retry_lookup_failure_and_tag_mismatch(self):
        cases = (
            ("existing release", {"STUB_EXISTING_TAGS": "v0.4.0\nv0.5.0"}),
            ("lookup failure", {"STUB_EXISTING_TAGS": "", "STUB_LOOKUP_STATUS": "1"}),
            ("moved tag sha", {"STUB_TAG_SHA": "cafebabe"}),
        )
        for label, overrides in cases:
            with self.subTest(label=label), tempfile.TemporaryDirectory() as tmp:
                root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
                result, writes, _ = self.run_publish(root, stub_dir, extra_env=overrides)
                self.assertNotEqual(result.returncode, 0, f"{label} should fail")
                self.assertFalse(writes.exists(), f"{label} must not call gh release create")

    def test_publish_refuses_missing_asset_bad_checksum_and_missing_notes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
            (root / "dist/scribe-x86_64-unknown-linux-gnu").unlink()
            result, writes, _ = self.run_publish(root, stub_dir)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(writes.exists())

        with tempfile.TemporaryDirectory() as tmp:
            root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
            (root / "dist/scribe-aarch64-apple-darwin.sha256").write_text("0" * 64 + "\n")
            result, writes, _ = self.run_publish(root, stub_dir)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(writes.exists())

        with tempfile.TemporaryDirectory() as tmp:
            root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
            (root / "CHANGELOG.md").write_text("# Changelog\n\n## Unreleased\n", encoding="utf-8")
            result, writes, _ = self.run_publish(root, stub_dir)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(writes.exists())

        with tempfile.TemporaryDirectory() as tmp:
            root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
            result, writes, _ = self.run_publish(root, stub_dir, tag="v0.5.1")
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(writes.exists())

    def test_publish_rechecks_signed_identity_and_staged_payloads(self):
        def change_tag(index, root):
            if index == 0:
                path = root / "dist/scribe-checksums.txt"
                path.write_bytes(
                    path.read_bytes().replace(b"scribe-release v0.5.0", b"scribe-release v0.4.0")
                )

        def change_archive(index, root):
            if index == 1:
                (root / "dist/scribe-npm-0.5.0.tgz").write_bytes(b"changed")

        for change in (change_tag, change_archive):
            with self.subTest(change=change.__name__), tempfile.TemporaryDirectory() as tmp:
                root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
                result, writes, _ = self.run_publish(root, stub_dir, after_phase=change)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("Verified OK", result.stdout)
                self.assertFalse(writes.exists())

    def test_publish_refuses_missing_secret_and_wrong_public_key(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
            result, writes, _ = self.run_publish(
                root, stub_dir, extra_env={"SCRIBE_RELEASE_SIGNING_KEY_PEM": ""}
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(writes.exists())

        with tempfile.TemporaryDirectory() as tmp:
            root, stub_dir = self.prepare_fixture(tmp, version="0.5.0")
            other_private = Path(tmp) / "other.pem"
            subprocess.run(
                [
                    "openssl",
                    "genpkey",
                    "-algorithm",
                    "RSA",
                    "-pkeyopt",
                    "rsa_keygen_bits:2048",
                    "-out",
                    str(other_private),
                ],
                check=True,
                capture_output=True,
            )
            subprocess.run(
                [
                    "openssl",
                    "pkey",
                    "-in",
                    str(other_private),
                    "-pubout",
                    "-out",
                    str(root / "release-signing.pub"),
                ],
                check=True,
                capture_output=True,
            )
            result, writes, _ = self.run_publish(root, stub_dir)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(writes.exists())


class ShellCommand(NamedTuple):
    """One logical shell command with its redirections, heredocs, and trailing separator."""

    words: tuple
    redirects: tuple
    heredocs: tuple
    sep_after: str
    raw_words: tuple  # Preserve quoting for shell patterns and reserved words.


class JsToken(NamedTuple):
    """One JavaScript token produced by tokenize_js."""

    kind: str  # IDENT, NUMBER, STRING, TEMPLATE, REGEX, PUNCT
    text: str
    value: str


def _load_direction_lex():
    """Load the repository's shared Rust lexer without modifying sys.path."""
    module_path = ROOT / "scripts/direction_lex.py"
    spec = importlib.util.spec_from_file_location("direction_lex", module_path)
    if spec is None or spec.loader is None:
        raise AssertionError(f"could not load Rust lexer at {module_path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


DIRECTION_LEX = _load_direction_lex()


def _skip_shell_substitution(text, start):
    """Return index immediately after a balanced `$(...)` starting at `start`."""
    index = start + 2
    depth = 1
    quote = None
    while index < len(text) and depth > 0:
        char = text[index]
        if quote == "'":
            if char == "'":
                quote = None
            index += 1
            continue
        if char == "\\" and index + 1 < len(text):
            index += 2
            continue
        if quote == '"':
            if char == '"':
                quote = None
            elif char == "$" and index + 1 < len(text) and text[index + 1] == "(":
                index = _skip_shell_substitution(text, index)
                continue
            index += 1
            continue
        if char in ("'", '"'):
            quote = char
        elif char == "$" and index + 1 < len(text) and text[index + 1] == "(":
            depth += 1
            index += 2
            continue
        elif char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
        index += 1
    return index


def _skip_shell_braces(text, start):
    """Return index immediately after a balanced `${...}` starting at `start`."""
    index = start + 2
    depth = 1
    quote = None
    while index < len(text) and depth > 0:
        char = text[index]
        if quote == "'":
            if char == "'":
                quote = None
            index += 1
            continue
        if char == "\\" and index + 1 < len(text):
            index += 2
            continue
        if quote == '"':
            if char == '"':
                quote = None
            index += 1
            continue
        if char in ("'", '"'):
            quote = char
        elif char == "{":
            depth += 1
        elif char == "}":
            depth -= 1
        index += 1
    return index


def _read_shell_word(text, start):
    """Read one shell word, stripping unescaped quotes and keeping expansions intact."""
    length = len(text)
    index = start
    parts = []
    while index < length:
        char = text[index]
        if text.startswith("\\\n", index):
            index += 2
            continue
        if char in " \t\n;|&()<>":
            break
        if char == "'":
            end = text.find("'", index + 1)
            if end == -1:
                parts.append(text[index + 1 :])
                index = length
                break
            parts.append(text[index + 1 : end])
            index = end + 1
            continue
        if char == '"':
            index += 1
            while index < length:
                inner = text[index]
                if text.startswith("\\\n", index):
                    index += 2
                    continue
                if inner == "\\" and index + 1 < length and text[index + 1] in '$`"\\':
                    parts.append(text[index + 1])
                    index += 2
                    continue
                if inner == '"':
                    index += 1
                    break
                if inner == "$" and index + 1 < length and text[index + 1] == "(":
                    end = _skip_shell_substitution(text, index)
                    parts.append(text[index:end])
                    index = end
                    continue
                if inner == "$" and index + 1 < length and text[index + 1] == "{":
                    end = _skip_shell_braces(text, index)
                    parts.append(text[index:end])
                    index = end
                    continue
                parts.append(inner)
                index += 1
            continue
        if char == "\\" and index + 1 < length:
            parts.append(text[index + 1])
            index += 2
            continue
        if char == "$" and index + 1 < length and text[index + 1] == "(":
            end = _skip_shell_substitution(text, index)
            parts.append(text[index:end])
            index = end
            continue
        if char == "$" and index + 1 < length and text[index + 1] == "{":
            end = _skip_shell_braces(text, index)
            parts.append(text[index:end])
            index = end
            continue
        parts.append(char)
        index += 1
    return "".join(parts), index


def parse_shell_commands(text):
    """Parse POSIX shell text into logical ShellCommand items with heredocs attached."""
    commands = []
    words = []
    raw_words = []
    redirects = []
    pending_heredocs = []
    completed_heredocs = []
    expect_redir = False
    index = 0
    length = len(text)

    def flush(sep):
        nonlocal words, raw_words, redirects, completed_heredocs, expect_redir
        # Preserve subshell boundaries and operators following `)` even when
        # there is no preceding command.
        if (
            words
            or redirects
            or completed_heredocs
            or sep in ("(", ")")
            or (sep in ("||", "&&", "|") and commands and commands[-1].sep_after == ")")
        ):
            commands.append(
                ShellCommand(
                    tuple(words),
                    tuple(redirects),
                    tuple(completed_heredocs),
                    sep,
                    tuple(raw_words),
                )
            )
            words = []
            raw_words = []
            redirects = []
            completed_heredocs = []
        expect_redir = False

    def read_heredocs(pos):
        nonlocal completed_heredocs
        while pending_heredocs:
            delimiter, strip_tabs = pending_heredocs.pop(0)
            body_lines = []
            while pos < length:
                line_end = text.find("\n", pos)
                if line_end == -1:
                    raw_line = text[pos:]
                    pos = length
                else:
                    raw_line = text[pos:line_end]
                    pos = line_end + 1
                compared = raw_line.lstrip("\t") if strip_tabs else raw_line
                if compared == delimiter:
                    break
                body_lines.append(compared if strip_tabs else raw_line)
            completed_heredocs.append((delimiter, "\n".join(body_lines)))
        return pos

    while index < length:
        if text.startswith("\\\n", index):
            index += 2
            continue
        char = text[index]
        if char in " \t":
            index += 1
            continue
        if char == "#" and (index == 0 or text[index - 1] in " \t\n;|&()"):
            newline = text.find("\n", index)
            index = length if newline == -1 else newline
            continue
        if char == "\n":
            index += 1
            if pending_heredocs:
                index = read_heredocs(index)
            flush("\n")
            continue
        if text.startswith("||", index) or text.startswith("&&", index):
            sep = text[index : index + 2]
            index += 2
            flush(sep)
            continue
        if text.startswith(";;", index):
            index += 2
            # An arm terminator can follow the body on a line of its own.
            flush(";")
            commands.append(ShellCommand((), (), (), ";;", ()))
            continue
        if char in ";|&":
            index += 1
            flush(char)
            continue
        if char in "()":
            flush(char)
            index += 1
            continue
        if text.startswith("<<-", index):
            index += 3
            while index < length and text[index] in " \t":
                index += 1
            delim, index = _read_shell_word(text, index)
            pending_heredocs.append((delim, True))
            redirects.append(("<<-", delim))
            continue
        if text.startswith("<<", index) and not text.startswith("<<<", index):
            index += 2
            while index < length and text[index] in " \t":
                index += 1
            delim, index = _read_shell_word(text, index)
            pending_heredocs.append((delim, False))
            redirects.append(("<<", delim))
            continue
        redir_match = re.match(r"(?:\d+)?(?:>>|>&|<&|<>|>|<)", text[index:])
        if redir_match:
            op = redir_match.group(0)
            index += len(op)
            while index < length and text[index] in " \t":
                index += 1
            if index < length and text[index] not in "\n;|&()<>":
                target, index = _read_shell_word(text, index)
                redirects.append((op, target))
            else:
                redirects.append((op, ""))
                expect_redir = True
            continue
        start = index
        word, index = _read_shell_word(text, index)
        if expect_redir:
            op, _ = redirects[-1]
            redirects[-1] = (op, word)
            expect_redir = False
            continue
        raw = text[start:index]
        words.append(word)
        raw_words.append(raw)
        if len(words) == 1 and raw in ("if", "then", "elif", "else", "while", "until", "do", "{"):
            flush("")
        elif len(words) == 3 and raw_words[0] == "case" and raw == "in":
            # The first pattern may start on the same line as the header.
            flush("")
    flush("")
    return commands


def _shell_closer(commands, cursor, keyword):
    """Return the closing keyword's index unless a redirect could skip the group."""
    if cursor < len(commands):
        cmd = commands[cursor]
        if cmd.raw_words == (keyword,) and not cmd.redirects:
            return cursor
    return None


def _shell_case_end(commands, cursor):
    """Return the matching esac only for exhaustive, terminating status arms."""
    while cursor < len(commands):
        pattern = commands[cursor]
        if pattern.sep_after != ")" or len(pattern.raw_words) != 1:
            return None
        default = pattern.raw_words == ("*",)
        end = _shell_handler_end(commands, cursor + 1, diagnostics=True)
        if end is None or commands[end].sep_after not in (";", "\n"):
            return None
        cursor = end + 1
        if cursor < len(commands) and commands[cursor].sep_after == ";;":
            cursor += 1
        elif not default:
            return None
        if default:
            return _shell_closer(commands, cursor, "esac")
    return None


def _shell_handler_end(commands, cursor, *, diagnostics=False):
    """Recognize only unconditional stops, optionally after diagnostics in a list."""
    while cursor < len(commands):
        cmd = commands[cursor]
        if (
            diagnostics
            and cmd.words
            and cmd.words[0] in ("echo", "printf")
            and cmd.sep_after in (";", "\n")
        ):
            cursor += 1
            continue
        if cmd.raw_words == ("{",):
            end = _shell_handler_end(commands, cursor + 1, diagnostics=True)
            if end is None or commands[end].sep_after not in (";", "\n"):
                return None
            return _shell_closer(commands, end + 1, "}")
        if cmd.words == ("case", "$?", "in") and cmd.raw_words[0] == "case":
            return _shell_case_end(commands, cursor + 1)
        if not cmd.words or cmd.redirects:
            return None
        if cmd.words[0] in ("fail", "die"):
            return cursor
        if len(cmd.words) == 2 and cmd.words[0] == "exit":
            status = cmd.words[1]
            if re.fullmatch(r"[1-9][0-9]{0,2}", status) and int(status) <= 255:
                return cursor
        return None
    return None


def _is_shell_fail_closed(commands, cmd_index):
    """Require the immediate right side of || to halt on every path."""
    if commands[cmd_index].sep_after != "||":
        return False
    end = _shell_handler_end(commands, cmd_index + 1)
    return end is not None and commands[end].sep_after in (";", "\n", "")


def _is_standalone_under_set_eu(commands, set_eu_idx, verify_idx):
    """Return True when set -eu and verify_idx both run unconditionally at top level."""
    if not (set_eu_idx < verify_idx < len(commands)):
        return False
    if commands[set_eu_idx].sep_after not in (";", "\n"):
        return False
    if set_eu_idx > 0 and commands[set_eu_idx - 1].sep_after not in (";", "\n", "&", "("):
        return False
    if commands[verify_idx].sep_after not in (";", "\n"):
        return False
    if commands[verify_idx - 1].sep_after not in (";", "\n", "&"):
        return False

    stack = []
    scopes = []
    subshell_close = {}
    for idx, cmd in enumerate(commands):
        raw = cmd.raw_words
        if raw == ("}",):
            if not stack or stack[-1][0] != "brace":
                return False
            stack.pop()
            scopes.append(tuple(stack))
            continue
        if raw == ("then",):
            if not stack or stack[-1][0] not in ("if", "elif"):
                return False
            stack[-1] = ("then", stack[-1][1])
            scopes.append(tuple(stack))
            continue
        if raw == ("elif",):
            if not stack or stack[-1][0] != "then":
                return False
            stack[-1] = ("elif", stack[-1][1])
            scopes.append(tuple(stack))
            continue
        if raw == ("else",):
            if not stack or stack[-1][0] != "then":
                return False
            stack[-1] = ("else", stack[-1][1])
            scopes.append(tuple(stack))
            continue
        if raw == ("fi",):
            if not stack or stack[-1][0] not in ("then", "else"):
                return False
            stack.pop()
            scopes.append(tuple(stack))
            continue
        if raw == ("do",):
            if not stack or stack[-1][0] not in ("for", "while", "until"):
                return False
            stack[-1] = ("do", stack[-1][1])
            scopes.append(tuple(stack))
            continue
        if raw == ("done",):
            if not stack or stack[-1][0] != "do":
                return False
            stack.pop()
            scopes.append(tuple(stack))
            continue
        if raw == ("esac",):
            if not stack or stack[-1][0] not in ("case_pattern", "case_lparen", "case_body"):
                return False
            stack.pop()
            scopes.append(tuple(stack))
            continue

        scopes.append(tuple(stack))

        if stack and stack[-1][0] == "case_pattern" and not cmd.words and cmd.sep_after == "(":
            stack[-1] = ("case_lparen", stack[-1][1])
        elif stack and stack[-1][0] in ("case_pattern", "case_lparen") and cmd.sep_after == ")":
            stack[-1] = ("case_body", stack[-1][1])
        elif cmd.sep_after == "(":
            stack.append(("subshell", idx))
        elif cmd.sep_after == ")":
            if not stack or stack[-1][0] != "subshell":
                return False
            _, open_idx = stack.pop()
            subshell_close[open_idx] = idx
        elif raw == ("{",):
            stack.append(("brace", idx))
        elif raw == ("if",):
            stack.append(("if", idx))
        elif raw and raw[0] in ("while", "until", "for"):
            stack.append((raw[0], idx))
        elif len(raw) == 3 and raw[0] == "case" and raw[2] == "in":
            stack.append(("case_pattern", idx))
        elif stack and stack[-1][0] == "case_body" and cmd.sep_after == ";;":
            stack[-1] = ("case_pattern", stack[-1][1])

    set_scope = scopes[set_eu_idx]
    if set_scope != scopes[verify_idx]:
        return False
    if not set_scope:
        return True
    if len(set_scope) != 1 or set_scope[0][0] != "subshell":
        return False
    outer_open_idx = set_scope[0][1]
    if commands[outer_open_idx].words:
        return False
    if outer_open_idx > 0 and commands[outer_open_idx - 1].sep_after not in (";", "\n", "&"):
        return False
    close_idx = subshell_close.get(outer_open_idx)
    if close_idx is None:
        return False
    after_idx = close_idx + 1
    if after_idx < len(commands):
        after = commands[after_idx]
        if not after.words and after.sep_after in ("||", "&&", "|"):
            return False
    return True


def _find_openssl_verify(commands, key_token, sig_token, manifest_token):
    """Return index of openssl dgst -sha256 -verify matching key, sig, and manifest."""
    for idx, cmd in enumerate(commands):
        words = cmd.words
        if len(words) < 7 or words[0] != "openssl" or words[1] != "dgst":
            continue
        if "-sha256" not in words or "-verify" not in words or "-signature" not in words:
            continue
        verify_idx = words.index("-verify")
        sig_idx = words.index("-signature")
        if verify_idx + 1 >= len(words) or sig_idx + 1 >= len(words):
            continue
        if words[verify_idx + 1] != key_token or words[sig_idx + 1] != sig_token:
            continue
        if manifest_token in words[sig_idx + 2 :]:
            return idx
    return None


def _normalized_awk(program):
    """Collapse whitespace in an awk script for token-level invariant checks."""
    return " ".join(program.split())


def _find_tag_binding_awk(commands, tag_var, manifest_token):
    """Return index of the awk command binding `# scribe-release <tag>` to count == 1."""
    for idx, cmd in enumerate(commands):
        words = cmd.words
        if not words or words[0] != "awk":
            continue
        if manifest_token not in words:
            continue
        if "-v" not in words:
            continue
        has_tag_var = any(
            words[pos] == "-v" and pos + 1 < len(words) and words[pos + 1] == f"tag={tag_var}"
            for pos in range(len(words))
        )
        if not has_tag_var:
            continue
        programs = [word for word in words[1:] if "scribe-release" in word]
        if not programs:
            continue
        norm = _normalized_awk(programs[0])
        if (
            "/^# scribe-release /" in norm
            and "count++" in norm
            and '"# scribe-release " tag' in norm
            and "count == 1 && valid" in norm
        ):
            return idx
    return None


def _find_signed_digest_awk(commands, asset_expr, manifest_token):
    """Return index of the awk command extracting the signed checksum for `asset_expr`."""
    for idx, cmd in enumerate(commands):
        # Also inspect command substitutions like `expected=$(awk ...)`.
        candidates = [cmd]
        for word in cmd.words:
            if "=$(awk " in word:
                inner_start = word.index("$(") + 2
                inner_end = word.rfind(")")
                if inner_end > inner_start:
                    candidates.extend(parse_shell_commands(word[inner_start:inner_end]))
        for candidate in candidates:
            words = candidate.words
            if not words or words[0] != "awk":
                continue
            if manifest_token not in words:
                continue
            has_asset = any(
                words[pos] == "-v"
                and pos + 1 < len(words)
                and words[pos + 1] == f"asset={asset_expr}"
                for pos in range(len(words))
            )
            if not has_asset:
                continue
            programs = [word for word in words[1:] if "seen[" in word or "digest" in word]
            if not programs:
                continue
            norm = _normalized_awk(programs[0])
            if (
                "NF != 2" in norm
                and "length($1) != 64" in norm
                and "digest" in norm
                and "exit 1" in norm
            ):
                return idx
    return None


def _has_https_curl_flags(cmd):
    """Return True when a curl invocation pins both --proto and --proto-redir to =https."""
    words = cmd.words
    if not words or words[0] != "curl":
        return False
    proto_ok = any(
        words[pos] == "--proto" and pos + 1 < len(words) and words[pos + 1] == "=https"
        for pos in range(len(words))
    )
    redir_ok = any(
        words[pos] == "--proto-redir" and pos + 1 < len(words) and words[pos + 1] == "=https"
        for pos in range(len(words))
    )
    return proto_ok and redir_ok


def check_install_sh(install_text, expected_pub_key):
    """Assert install.sh verifies signature, key trust, tag binding, and digest before install."""
    commands = parse_shell_commands(install_text)

    curl_indices = [idx for idx, cmd in enumerate(commands) if cmd.words and cmd.words[0] == "curl"]
    if not curl_indices:
        raise AssertionError("install.sh: missing curl invocation in download helper")
    for curl_idx in curl_indices:
        if not _has_https_curl_flags(commands[curl_idx]):
            raise AssertionError(
                "install.sh: curl must pass --proto '=https' and --proto-redir '=https'"
            )

    # Embedded trusted public key must match release-signing.pub byte-for-byte.
    embedded_keys = [
        body.strip()
        for cmd in commands
        if cmd.words
        and cmd.words[0] == "cat"
        and any(tgt == "$signing_pub" for _, tgt in cmd.redirects)
        for delim, body in cmd.heredocs
        if delim == "SIGNING_PUB"
    ]
    if len(embedded_keys) != 1:
        raise AssertionError(
            f"install.sh: expected one embedded SIGNING_PUB heredoc, found {len(embedded_keys)}"
        )
    if embedded_keys[0] != expected_pub_key.strip():
        raise AssertionError("install.sh: embedded SIGNING_PUB does not match release-signing.pub")

    # Test/ops key override must be gated by explicit trust-change acknowledgement.
    override_idx = next(
        (
            idx
            for idx, cmd in enumerate(commands)
            if "SCRIBE_RELEASE_PUBLIC_KEY_FILE" in " ".join(cmd.words) and "-n" in cmd.words
        ),
        None,
    )
    override_copy_idx = next(
        (
            idx
            for idx, cmd in enumerate(commands)
            if cmd.words
            and cmd.words[0] == "cat"
            and "$SCRIBE_RELEASE_PUBLIC_KEY_FILE" in cmd.words
            and any(tgt == "$signing_pub" for _, tgt in cmd.redirects)
        ),
        None,
    )
    if override_copy_idx is not None:
        if override_idx is None or override_idx >= override_copy_idx:
            raise AssertionError(
                "install.sh: SCRIBE_RELEASE_PUBLIC_KEY_FILE override must be checked before use"
            )
        ack_idx = next(
            (
                idx
                for idx in range(override_idx, override_copy_idx)
                if "${SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE:-}"
                in commands[idx].words
                and "1" in commands[idx].words
                and _is_shell_fail_closed(commands, idx)
            ),
            None,
        )
        if ack_idx is None:
            raise AssertionError(
                "install.sh: SCRIBE_RELEASE_PUBLIC_KEY_FILE must require "
                "SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1 fail-closed"
            )

    manifest_dl = next(
        (
            idx
            for idx, cmd in enumerate(commands)
            if cmd.words
            and cmd.words[0] == "download"
            and "$release_url/scribe-checksums.txt" in cmd.words
            and "$scratch/scribe-checksums.txt" in cmd.words
        ),
        None,
    )
    sig_dl = next(
        (
            idx
            for idx, cmd in enumerate(commands)
            if cmd.words
            and cmd.words[0] == "download"
            and "$release_url/scribe-checksums.txt.sig" in cmd.words
            and "$scratch/scribe-checksums.txt.sig" in cmd.words
        ),
        None,
    )
    if manifest_dl is None:
        raise AssertionError("install.sh: missing download of scribe-checksums.txt")
    if sig_dl is None:
        raise AssertionError("install.sh: missing download of scribe-checksums.txt.sig")

    verify_idx = _find_openssl_verify(
        commands,
        "$signing_pub",
        "$scratch/scribe-checksums.txt.sig",
        "$scratch/scribe-checksums.txt",
    )
    if verify_idx is None:
        raise AssertionError(
            "install.sh: missing openssl dgst -sha256 -verify of scribe-checksums.txt.sig"
        )
    if not _is_shell_fail_closed(commands, verify_idx):
        raise AssertionError(
            "install.sh: openssl signature verification must fail closed on failure"
        )

    tag_idx = _find_tag_binding_awk(commands, "$version", "$scratch/scribe-checksums.txt")
    if tag_idx is None:
        raise AssertionError(
            "install.sh: missing exact single `# scribe-release <version>` tag-binding check"
        )
    if not _is_shell_fail_closed(commands, tag_idx):
        raise AssertionError("install.sh: `# scribe-release` tag-binding check must fail closed")

    expected_idx = _find_signed_digest_awk(commands, "$asset", "$scratch/scribe-checksums.txt")
    if expected_idx is None:
        raise AssertionError(
            "install.sh: missing signed checksum extraction from scribe-checksums.txt"
        )
    if not _is_shell_fail_closed(commands, expected_idx):
        raise AssertionError("install.sh: signed checksum extraction must fail closed")

    binary_dl = next(
        (
            idx
            for idx, cmd in enumerate(commands)
            if cmd.words
            and cmd.words[0] == "download"
            and "$release_url/$asset" in cmd.words
            and "$scratch/scribe" in cmd.words
        ),
        None,
    )
    if binary_dl is None:
        raise AssertionError("install.sh: missing binary download of $release_url/$asset")

    # Refuse downloading an unsigned sidecar digest to trust instead of the manifest.
    sidecar_dl = next(
        (
            idx
            for idx, cmd in enumerate(commands)
            if cmd.words
            and cmd.words[0] == "download"
            and any(word.endswith(".sha256") for word in cmd.words)
        ),
        None,
    )
    if sidecar_dl is not None:
        raise AssertionError(
            "install.sh: must not download an unsigned .sha256 sidecar instead of the signed list"
        )

    checksum_cmp = next(
        (
            idx
            for idx, cmd in enumerate(commands)
            if cmd.words
            and cmd.words[0] in ("[", "test")
            and "${actual%% *}" in cmd.words
            and "$expected" in cmd.words
            and "=" in cmd.words
            and _is_shell_fail_closed(commands, idx)
        ),
        None,
    )
    if checksum_cmp is None:
        raise AssertionError(
            "install.sh: missing fail-closed SHA-256 comparison of downloaded binary vs $expected"
        )

    install_step = next(
        (
            idx
            for idx, cmd in enumerate(commands)
            if cmd.words and cmd.words[0] == "install" and "$staged" in cmd.words
        ),
        None,
    )
    if install_step is None:
        raise AssertionError("install.sh: missing staging install step")

    if not (manifest_dl < verify_idx and sig_dl < verify_idx):
        raise AssertionError(
            "install.sh: scribe-checksums.txt and .sig must be downloaded before signature verify"
        )
    if not (verify_idx < tag_idx < expected_idx < binary_dl < checksum_cmp < install_step):
        raise AssertionError(
            "install.sh: auth steps must run in order: verify -> tag binding -> signed digest -> "
            "binary download -> checksum compare -> install"
        )


_JS_REGEX_PREFIX_KEYWORDS = {
    "return",
    "throw",
    "if",
    "else",
    "case",
    "typeof",
    "void",
    "delete",
    "in",
    "of",
    "new",
    "await",
    "yield",
}
_JS_MULTI_PUNCT = (
    "===",
    "!==",
    ">>>",
    "==",
    "!=",
    "<=",
    ">=",
    "&&",
    "||",
    "=>",
    "+=",
    "-=",
    "++",
    "--",
    "??",
    "?.",
    "...",
)


def tokenize_js(text):
    """Tokenize JavaScript enough for structural contract checks without brittle regexes."""
    tokens = []
    index = 0
    length = len(text)
    while index < length:
        char = text[index]
        if char in " \t\r\n":
            index += 1
            continue
        if text.startswith("//", index):
            newline = text.find("\n", index)
            index = length if newline == -1 else newline + 1
            continue
        if text.startswith("/*", index):
            end = text.find("*/", index + 2)
            if end == -1:
                break
            index = end + 2
            continue
        if char in ("'", '"'):
            start = index
            index += 1
            chars = []
            while index < length:
                inner = text[index]
                if inner == "\\" and index + 1 < length:
                    chars.append(text[index : index + 2])
                    index += 2
                    continue
                if inner == char:
                    index += 1
                    break
                chars.append(inner)
                index += 1
            tokens.append(JsToken("STRING", text[start:index], "".join(chars)))
            continue
        if char == "`":
            start = index
            index += 1
            depth = 0
            while index < length:
                inner = text[index]
                if inner == "\\" and index + 1 < length:
                    index += 2
                    continue
                if depth == 0 and inner == "`":
                    index += 1
                    break
                if text.startswith("${", index):
                    depth += 1
                    index += 2
                    continue
                if depth > 0 and inner == "}":
                    depth -= 1
                index += 1
            raw = text[start:index]
            tokens.append(JsToken("TEMPLATE", raw, raw[1:-1]))
            continue
        if char == "/":
            prev = tokens[-1] if tokens else None
            regex_ok = prev is None or (
                (prev.kind == "PUNCT" and prev.text in "([{,;:=!?&|+-*%^~")
                or (prev.kind == "IDENT" and prev.text in _JS_REGEX_PREFIX_KEYWORDS)
            )
            if regex_ok:
                start = index
                index += 1
                in_class = False
                while index < length:
                    inner = text[index]
                    if inner == "\\" and index + 1 < length:
                        index += 2
                        continue
                    if inner == "[":
                        in_class = True
                    elif inner == "]":
                        in_class = False
                    elif inner == "/" and not in_class:
                        index += 1
                        while index < length and text[index].isalpha():
                            index += 1
                        break
                    index += 1
                raw = text[start:index]
                tokens.append(JsToken("REGEX", raw, raw))
                continue
        if char.isalpha() or char in "_$":
            start = index
            index += 1
            while index < length and (text[index].isalnum() or text[index] in "_$"):
                index += 1
            word = text[start:index]
            tokens.append(JsToken("IDENT", word, word))
            continue
        if char.isdigit():
            start = index
            index += 1
            while index < length and (text[index].isalnum() or text[index] in "._"):
                index += 1
            num = text[start:index]
            tokens.append(JsToken("NUMBER", num, num))
            continue
        matched = next((op for op in _JS_MULTI_PUNCT if text.startswith(op, index)), None)
        if matched is not None:
            tokens.append(JsToken("PUNCT", matched, matched))
            index += len(matched)
            continue
        tokens.append(JsToken("PUNCT", char, char))
        index += 1
    return tokens


def _match_balanced(tokens, open_idx, open_tok, close_tok):
    """Return index of the matching close_tok for open_tok at open_idx."""
    depth = 0
    for idx in range(open_idx, len(tokens)):
        if tokens[idx].kind == "PUNCT" and tokens[idx].text == open_tok:
            depth += 1
        elif tokens[idx].kind == "PUNCT" and tokens[idx].text == close_tok:
            depth -= 1
            if depth == 0:
                return idx
    raise AssertionError(f"unbalanced {open_tok!r} starting at token {open_idx}")


def _extract_js_function(tokens, name):
    """Return (params_tokens, body_tokens) for `function <name>(...) { ... }`."""
    for idx in range(len(tokens) - 2):
        if (
            tokens[idx].kind == "IDENT"
            and tokens[idx].text == "function"
            and tokens[idx + 1].kind == "IDENT"
            and tokens[idx + 1].text == name
            and tokens[idx + 2].kind == "PUNCT"
            and tokens[idx + 2].text == "("
        ):
            params_end = _match_balanced(tokens, idx + 2, "(", ")")
            brace_start = params_end + 1
            if brace_start >= len(tokens) or tokens[brace_start].text != "{":
                raise AssertionError(f"expected '{{' after signature of function {name}")
            brace_end = _match_balanced(tokens, brace_start, "{", "}")
            return tokens[idx + 3 : params_end], tokens[brace_start + 1 : brace_end]
    raise AssertionError(f"missing JavaScript function {name!r}")


def _find_js_subseq(tokens, pattern, start=0, end=None):
    """Find first index in tokens[start:end] matching (kind, value) pattern entries."""
    limit = len(tokens) if end is None else end
    pat_len = len(pattern)
    for idx in range(start, limit - pat_len + 1):
        matched = True
        for offset, (kind, value) in enumerate(pattern):
            tok = tokens[idx + offset]
            if kind is not None and tok.kind != kind:
                matched = False
                break
            if value is not None and tok.value != value:
                matched = False
                break
        if matched:
            return idx
    return None


def _js_if_throws(body, if_idx):
    """Return True when the `if (...)` starting at if_idx has a consequent containing `throw`."""
    if if_idx + 1 >= len(body) or body[if_idx + 1].text != "(":
        return False
    cond_end = _match_balanced(body, if_idx + 1, "(", ")")
    consequent_start = cond_end + 1
    if consequent_start >= len(body):
        return False
    if body[consequent_start].text == "{":
        consequent_end = _match_balanced(body, consequent_start, "{", "}")
        consequent = body[consequent_start + 1 : consequent_end]
    else:
        semi = next(
            (pos for pos in range(consequent_start, len(body)) if body[pos].text == ";"),
            len(body),
        )
        consequent = body[consequent_start:semi]
    return any(tok.kind == "IDENT" and tok.text == "throw" for tok in consequent)


def check_npm_installer(js_text, expected_pub_key=None, bundled_pub_key=None):
    """Assert npm/scripts/install-binary.js authenticates manifest, tag, and binary."""
    if expected_pub_key is not None and bundled_pub_key is not None:
        if bundled_pub_key.strip() != expected_pub_key.strip():
            raise AssertionError(
                "npm/scripts/release-signing.pub does not match release-signing.pub"
            )

    tokens = tokenize_js(js_text)
    params, body = _extract_js_function(tokens, "install")

    # Default public key must come from bundled release-signing.pub.
    pub_default = _find_js_subseq(
        params,
        [
            ("IDENT", "publicKey"),
            ("PUNCT", "="),
            ("IDENT", "fs"),
            ("PUNCT", "."),
            ("IDENT", "readFileSync"),
            ("PUNCT", "("),
            ("IDENT", "path"),
            ("PUNCT", "."),
            ("IDENT", "join"),
            ("PUNCT", "("),
            ("IDENT", "__dirname"),
            ("PUNCT", ","),
            ("STRING", "release-signing.pub"),
            ("PUNCT", ")"),
            ("PUNCT", ")"),
        ],
    )
    if pub_default is None:
        raise AssertionError(
            "install-binary.js: install() must default publicKey to bundled release-signing.pub"
        )

    manifest_url_idx = _find_js_subseq(
        body,
        [
            ("IDENT", "manifestUrl"),
            ("PUNCT", "="),
            ("IDENT", "new"),
            ("IDENT", "URL"),
            ("PUNCT", "("),
            ("STRING", "scribe-checksums.txt"),
            ("PUNCT", ","),
            ("IDENT", "binaryUrl"),
            ("PUNCT", ")"),
            ("PUNCT", "."),
            ("IDENT", "href"),
        ],
    )
    if manifest_url_idx is None:
        raise AssertionError(
            "install-binary.js: missing manifestUrl resolving scribe-checksums.txt"
        )

    manifest_fetch = _find_js_subseq(
        body,
        [
            ("IDENT", "manifest"),
            ("PUNCT", "="),
            ("IDENT", "await"),
            ("IDENT", "fetchAsset"),
            ("PUNCT", "("),
            ("IDENT", "fetch"),
            ("PUNCT", ","),
            ("IDENT", "manifestUrl"),
        ],
    )
    if manifest_fetch is None:
        raise AssertionError("install-binary.js: missing fetch of scribe-checksums.txt manifest")

    sig_fetch = _find_js_subseq(
        body,
        [
            ("IDENT", "signature"),
            ("PUNCT", "="),
            ("IDENT", "await"),
            ("IDENT", "fetchAsset"),
            ("PUNCT", "("),
            ("IDENT", "fetch"),
            ("PUNCT", ","),
            ("IDENT", "manifestUrl"),
            ("PUNCT", "+"),
            ("STRING", ".sig"),
        ],
    )
    if sig_fetch is None:
        raise AssertionError("install-binary.js: missing fetch of scribe-checksums.txt.sig")

    verify_idx = _find_js_subseq(
        body,
        [
            ("IDENT", "if"),
            ("PUNCT", "("),
            ("PUNCT", "!"),
            ("IDENT", "crypto"),
            ("PUNCT", "."),
            ("IDENT", "verify"),
            ("PUNCT", "("),
            ("STRING", "sha256"),
            ("PUNCT", ","),
            ("IDENT", "manifest"),
            ("PUNCT", ","),
            ("IDENT", "publicKey"),
            ("PUNCT", ","),
            ("IDENT", "signature"),
            ("PUNCT", ")"),
            ("PUNCT", ")"),
        ],
    )
    if verify_idx is None or not _js_if_throws(body, verify_idx):
        raise AssertionError(
            "install-binary.js: missing fail-closed "
            "`if (!crypto.verify('sha256', manifest, publicKey, signature)) { throw ... }`"
        )

    tag_filter_idx = _find_js_subseq(
        body,
        [
            ("IDENT", "tags"),
            ("PUNCT", "="),
            ("IDENT", "lines"),
            ("PUNCT", "."),
            ("IDENT", "filter"),
        ],
    )
    has_tag_prefix = (
        tag_filter_idx is not None
        and _find_js_subseq(
            body,
            [
                ("IDENT", "startsWith"),
                ("PUNCT", "("),
                ("STRING", "# scribe-release "),
                ("PUNCT", ")"),
            ],
            start=tag_filter_idx,
            end=min(len(body), tag_filter_idx + 20),
        )
        is not None
    )
    tag_guard_idx = _find_js_subseq(
        body,
        [
            ("IDENT", "if"),
            ("PUNCT", "("),
            ("IDENT", "tags"),
            ("PUNCT", "."),
            ("IDENT", "length"),
            ("PUNCT", "!=="),
            ("NUMBER", "1"),
            ("PUNCT", "||"),
            ("IDENT", "tags"),
            ("PUNCT", "["),
            ("NUMBER", "0"),
            ("PUNCT", "]"),
            ("PUNCT", "!=="),
            ("STRING", "# scribe-release "),
            ("PUNCT", "+"),
            ("IDENT", "version"),
            ("PUNCT", ")"),
        ],
    )
    if not has_tag_prefix or tag_guard_idx is None or not _js_if_throws(body, tag_guard_idx):
        raise AssertionError(
            "install-binary.js: missing exact single `# scribe-release <version>` tag-binding guard"
        )

    dup_guard = _find_js_subseq(
        body,
        [
            ("IDENT", "entries"),
            ("PUNCT", "."),
            ("IDENT", "has"),
        ],
    )
    if dup_guard is None:
        raise AssertionError(
            "install-binary.js: missing duplicate-entry check when parsing signed checksums"
        )

    entries_guard_idx = _find_js_subseq(
        body,
        [
            ("IDENT", "if"),
            ("PUNCT", "("),
            ("IDENT", "entries"),
            ("PUNCT", "."),
            ("IDENT", "get"),
            ("PUNCT", "("),
            ("IDENT", "asset"),
            ("PUNCT", ")"),
            ("PUNCT", "!=="),
            ("IDENT", "digest"),
            ("PUNCT", ")"),
        ],
    )
    if entries_guard_idx is None or not _js_if_throws(body, entries_guard_idx):
        raise AssertionError(
            "install-binary.js: missing fail-closed signed manifest digest match for asset"
        )

    binary_fetch = _find_js_subseq(
        body,
        [
            ("IDENT", "binary"),
            ("PUNCT", "="),
            ("IDENT", "await"),
            ("IDENT", "fetchAsset"),
            ("PUNCT", "("),
            ("IDENT", "fetch"),
            ("PUNCT", ","),
            ("IDENT", "binaryUrl"),
        ],
    )
    if binary_fetch is None:
        raise AssertionError("install-binary.js: missing fetch of binaryUrl")

    verify_binary_idx = _find_js_subseq(
        body,
        [
            ("IDENT", "verifyBinary"),
            ("PUNCT", "("),
            ("IDENT", "asset"),
            ("PUNCT", ","),
            ("IDENT", "binary"),
            ("PUNCT", ","),
            ("IDENT", "checksumText"),
            ("PUNCT", ")"),
        ],
    )
    if verify_binary_idx is None:
        raise AssertionError("install-binary.js: missing verifyBinary(asset, binary, checksumText)")

    install_binary_idx = _find_js_subseq(
        body,
        [
            ("IDENT", "installBinary"),
            ("PUNCT", "("),
            ("IDENT", "binary"),
            ("PUNCT", ","),
            ("IDENT", "destPath"),
            ("PUNCT", ")"),
        ],
    )
    if install_binary_idx is None:
        raise AssertionError("install-binary.js: missing installBinary(binary, destPath)")

    if not (manifest_url_idx < manifest_fetch < verify_idx and sig_fetch < verify_idx):
        raise AssertionError(
            "install-binary.js: manifest and .sig must be fetched before crypto.verify"
        )
    if not (
        verify_idx < tag_guard_idx < entries_guard_idx < binary_fetch < verify_binary_idx
        and verify_binary_idx < install_binary_idx
    ):
        raise AssertionError(
            "install-binary.js: auth steps must run in order: crypto.verify -> tag binding -> "
            "signed digest match -> binary fetch -> verifyBinary -> installBinary"
        )


def extract_fenced_blocks(markdown_text):
    """Return list of (info_string, body) for every fenced code block in Markdown."""
    blocks = []
    lines = markdown_text.splitlines()
    idx = 0
    while idx < len(lines):
        match = re.match(r"^ {0,3}(`{3,}|~{3,})(.*)$", lines[idx])
        if match is None:
            idx += 1
            continue
        fence = match.group(1)
        info = match.group(2).strip()
        fence_char = fence[0]
        fence_len = len(fence)
        body_lines = []
        idx += 1
        while idx < len(lines):
            close_match = re.match(
                rf"^ {{0,3}}{re.escape(fence_char)}{{{fence_len},}}\s*$", lines[idx]
            )
            if close_match is not None:
                idx += 1
                break
            body_lines.append(lines[idx])
            idx += 1
        blocks.append((info, "\n".join(body_lines)))
    return blocks


def _command_executes_install_sh(cmd):
    """Return True if a parsed shell command invokes install.sh."""
    words = cmd.words
    if not words:
        return False
    shell_runners = {"sh", "bash", "dash", "zsh", ".", "source"}
    if words[0] in shell_runners and any("install.sh" in arg for arg in words[1:]):
        return True
    if words[0].endswith("/install.sh") or words[0] == "install.sh":
        return True
    return False


def _has_pipe_to_shell(commands):
    """Return True if any command pipes into a shell interpreter or eval."""
    shell_runners = {"sh", "bash", "dash", "zsh", "eval"}
    for idx, cmd in enumerate(commands[:-1]):
        if cmd.sep_after != "|":
            continue
        next_words = commands[idx + 1].words
        if next_words and next_words[0] in shell_runners:
            return True
    return False


def check_readme_bootstrap(readme_text):
    """Assert every README.md bootstrap block authenticates install.sh with signature and tag."""
    blocks = extract_fenced_blocks(readme_text)
    exec_blocks = []
    for info, body in blocks:
        commands = parse_shell_commands(body)
        if _has_pipe_to_shell(commands) and "install.sh" in body:
            raise AssertionError(
                "README.md: must never pipe downloaded install.sh directly to a shell"
            )
        if any(_command_executes_install_sh(cmd) for cmd in commands):
            exec_blocks.append((info, body, commands))

    if not exec_blocks:
        raise AssertionError("README.md: expected a bootstrap code block executing install.sh")

    for _, body, commands in exec_blocks:
        exec_idx = next(
            idx for idx, cmd in enumerate(commands) if _command_executes_install_sh(cmd)
        )

        # Must fail fast on error or unset variable before executing anything.
        set_eu_idx = next(
            (
                idx
                for idx, cmd in enumerate(commands)
                if cmd.words
                and cmd.words[0] == "set"
                and ("-eu" in cmd.words[1:] or ("-e" in cmd.words[1:] and "-u" in cmd.words[1:]))
            ),
            None,
        )
        if set_eu_idx is None or set_eu_idx >= exec_idx:
            raise AssertionError(
                "README.md: bootstrap block must run `set -eu` before executing install.sh"
            )

        # Must require an independently trusted SCRIBE_BOOTSTRAP_KEY and never overwrite it.
        key_assigned = any(
            cmd.words and cmd.words[0].startswith("SCRIBE_BOOTSTRAP_KEY=") for cmd in commands
        )
        if key_assigned:
            raise AssertionError(
                "README.md: bootstrap block must not assign SCRIBE_BOOTSTRAP_KEY from downloads"
            )
        key_guard_idx = next(
            (
                idx
                for idx, cmd in enumerate(commands)
                if cmd.words
                and cmd.words[0] == ":"
                and any(word.startswith("${SCRIBE_BOOTSTRAP_KEY:?") for word in cmd.words[1:])
            ),
            None,
        )
        if key_guard_idx is None or key_guard_idx >= exec_idx:
            raise AssertionError(
                "README.md: bootstrap block must require SCRIBE_BOOTSTRAP_KEY via `:?` guard"
            )

        # Verify manifest and signature are downloaded over HTTPS.
        curl_indices = [
            idx for idx, cmd in enumerate(commands) if cmd.words and cmd.words[0] == "curl"
        ]
        for curl_idx in curl_indices:
            if not _has_https_curl_flags(commands[curl_idx]):
                raise AssertionError(
                    "README.md: bootstrap curl commands must pin --proto '=https' and "
                    "--proto-redir '=https'"
                )
        manifest_dl = next(
            (
                idx
                for idx, cmd in enumerate(commands)
                if cmd.words
                and cmd.words[0] == "curl"
                and any("scribe-checksums.txt" in word for word in cmd.words)
                and not any("scribe-checksums.txt.sig" in word for word in cmd.words)
            ),
            None,
        )
        sig_dl = next(
            (
                idx
                for idx, cmd in enumerate(commands)
                if cmd.words
                and cmd.words[0] == "curl"
                and any("scribe-checksums.txt.sig" in word for word in cmd.words)
            ),
            None,
        )
        loop_dl = next(
            (
                idx
                for idx, cmd in enumerate(commands)
                if cmd.words
                and cmd.words[0] == "for"
                and "scribe-checksums.txt" in cmd.words
                and "scribe-checksums.txt.sig" in cmd.words
                and any(
                    commands[pos].words and commands[pos].words[0] == "curl"
                    for pos in range(idx + 1, min(len(commands), idx + 5))
                )
            ),
            None,
        )
        dl_ready_idx = (
            loop_dl
            if loop_dl is not None
            else (
                max(manifest_dl, sig_dl) if manifest_dl is not None and sig_dl is not None else None
            )
        )
        if dl_ready_idx is None:
            raise AssertionError(
                "README.md: bootstrap block must download scribe-checksums.txt and "
                "scribe-checksums.txt.sig before executing install.sh"
            )

        verify_idx = _find_openssl_verify(
            commands,
            "$SCRIBE_BOOTSTRAP_KEY",
            "$work/scribe-checksums.txt.sig",
            "$work/scribe-checksums.txt",
        )
        if verify_idx is None:
            raise AssertionError(
                "README.md: bootstrap block must verify scribe-checksums.txt.sig with "
                "openssl against $SCRIBE_BOOTSTRAP_KEY (unsigned digest alone is insufficient)"
            )
        # A standalone verify relies on set -e. An explicit handler must halt.
        standalone = _is_standalone_under_set_eu(commands, set_eu_idx, verify_idx)
        if not standalone and not _is_shell_fail_closed(commands, verify_idx):
            raise AssertionError(
                "README.md: bootstrap openssl signature verification must not suppress failures"
            )

        tag_idx = _find_tag_binding_awk(commands, "$tag", "$work/scribe-checksums.txt")
        if tag_idx is None:
            raise AssertionError(
                "README.md: bootstrap block must check exact single `# scribe-release <tag>`"
            )
        if not _is_shell_fail_closed(commands, tag_idx):
            raise AssertionError(
                "README.md: bootstrap `# scribe-release` tag-binding check must fail closed"
            )

        signed_idx = _find_signed_digest_awk(commands, "install.sh", "$work/scribe-checksums.txt")
        if signed_idx is None:
            raise AssertionError(
                "README.md: bootstrap block must extract signed install.sh digest from "
                "scribe-checksums.txt"
            )
        if not _is_shell_fail_closed(commands, signed_idx):
            raise AssertionError("README.md: bootstrap signed digest extraction must fail closed")

        cmp_idx = next(
            (
                idx
                for idx, cmd in enumerate(commands)
                if cmd.words
                and cmd.words[0] in ("[", "test")
                and "${actual%% *}" in cmd.words
                and "$signed" in cmd.words
                and "=" in cmd.words
                and _is_shell_fail_closed(commands, idx)
            ),
            None,
        )
        if cmp_idx is None:
            raise AssertionError(
                "README.md: bootstrap block must compare actual installer SHA-256 against $signed "
                "from the verified manifest"
            )

        if not (
            key_guard_idx < verify_idx
            and dl_ready_idx < verify_idx
            and verify_idx < tag_idx < signed_idx < cmp_idx < exec_idx
        ):
            raise AssertionError(
                "README.md: bootstrap checks must run in order: key guard + manifest/.sig "
                "download -> openssl verify -> tag binding -> signed digest -> compare -> sh "
                "install.sh"
            )


def _rust_code_tokens(rust_text):
    """Return non-whitespace, non-comment Rust tokens from direction_lex.tokenize."""
    return [tok for tok in DIRECTION_LEX.tokenize(rust_text) if tok.kind not in ("WS", "COMMENT")]


def _rust_match_balanced(tokens, open_idx, open_tok, close_tok):
    """Return index of matching close_tok for open_tok at open_idx in Rust token stream."""
    depth = 0
    for idx in range(open_idx, len(tokens)):
        if tokens[idx].kind == "PUNCT" and tokens[idx].text == open_tok:
            depth += 1
        elif tokens[idx].kind == "PUNCT" and tokens[idx].text == close_tok:
            depth -= 1
            if depth == 0:
                return idx
    raise AssertionError(f"unbalanced Rust delimiter {open_tok!r} at token {open_idx}")


def _extract_rust_fn_span(tokens, fn_name, start=0, end=None):
    """Return (params_tokens, body_tokens) for `fn <fn_name>(...) { ... }`."""
    limit = len(tokens) if end is None else end
    for idx in range(start, limit - 2):
        if (
            tokens[idx].kind == "IDENT"
            and tokens[idx].text == "fn"
            and tokens[idx + 1].kind == "IDENT"
            and tokens[idx + 1].text == fn_name
        ):
            cursor = idx + 2
            if cursor < limit and tokens[cursor].text == "<":
                cursor = _rust_match_balanced(tokens, cursor, "<", ">") + 1
            if cursor >= limit or tokens[cursor].text != "(":
                continue
            params_end = _rust_match_balanced(tokens, cursor, "(", ")")
            brace_start = params_end + 1
            while brace_start < limit and tokens[brace_start].text != "{":
                if tokens[brace_start].text == ";":
                    brace_start = -1
                    break
                brace_start += 1
            if brace_start == -1 or brace_start >= limit:
                continue
            brace_end = _rust_match_balanced(tokens, brace_start, "{", "}")
            return tokens[cursor + 1 : params_end], tokens[brace_start + 1 : brace_end]
    raise AssertionError(f"missing Rust function {fn_name!r}")


def _extract_rust_impl_span(tokens, trait_name, type_name):
    """Return token slice for `impl <trait_name> for <type_name> ... { ... }`."""
    for idx in range(len(tokens) - 4):
        if (
            tokens[idx].kind == "IDENT"
            and tokens[idx].text == "impl"
            and tokens[idx + 1].kind == "IDENT"
            and tokens[idx + 1].text == trait_name
            and tokens[idx + 2].kind == "IDENT"
            and tokens[idx + 2].text == "for"
            and tokens[idx + 3].kind == "IDENT"
            and tokens[idx + 3].text == type_name
        ):
            brace_start = idx + 4
            while brace_start < len(tokens) and tokens[brace_start].text != "{":
                brace_start += 1
            if brace_start >= len(tokens):
                break
            brace_end = _rust_match_balanced(tokens, brace_start, "{", "}")
            return tokens[brace_start + 1 : brace_end]
    raise AssertionError(f"missing Rust impl {trait_name} for {type_name}")


def _find_rust_subseq(tokens, pattern, start=0, end=None):
    """Find first index in Rust tokens matching (kind, value) pattern; None matches any."""
    limit = len(tokens) if end is None else end
    pat_len = len(pattern)
    for idx in range(start, limit - pat_len + 1):
        matched = True
        for offset, (kind, value) in enumerate(pattern):
            tok = tokens[idx + offset]
            if kind is not None and tok.kind != kind:
                matched = False
                break
            if value is not None:
                tok_val = (
                    DIRECTION_LEX.unquote_rust_string(tok) if tok.kind == "STRING" else tok.text
                )
                if tok_val != value:
                    matched = False
                    break
        if matched:
            return idx
    return None


def _split_rust_args(tokens, open_paren_idx):
    """Split tokens inside `(...)` at open_paren_idx on top-level commas."""
    close_idx = _rust_match_balanced(tokens, open_paren_idx, "(", ")")
    args = []
    cur = []
    depth_paren = 0
    depth_brace = 0
    depth_bracket = 0
    for tok in tokens[open_paren_idx + 1 : close_idx]:
        if tok.kind == "PUNCT":
            if tok.text == "(":
                depth_paren += 1
            elif tok.text == ")":
                depth_paren -= 1
            elif tok.text == "{":
                depth_brace += 1
            elif tok.text == "}":
                depth_brace -= 1
            elif tok.text == "[":
                depth_bracket += 1
            elif tok.text == "]":
                depth_bracket -= 1
            elif tok.text == "," and depth_paren == 0 and depth_brace == 0 and depth_bracket == 0:
                args.append(cur)
                cur = []
                continue
        cur.append(tok)
    if cur:
        args.append(cur)
    return args, close_idx


def _rust_string_value(tok):
    """Decode a Rust string/byte-string literal token into Python text."""
    return DIRECTION_LEX.unquote_rust_string(tok) or ""


def check_update_flow(flow_text):
    """Assert flow.rs authenticates npm-{release}.tgz via verified_asset before npm_upgrade."""
    tokens = _rust_code_tokens(flow_text)

    # 1. Owner::Npm arm of `report.binary = match &owner` must verify npm-{release}.tgz first.
    _, update_body = _extract_rust_fn_span(tokens, "update")
    binary_match_idx = _find_rust_subseq(
        update_body,
        [
            ("IDENT", "report"),
            ("PUNCT", "."),
            ("IDENT", "binary"),
            ("PUNCT", "="),
            ("IDENT", "match"),
            ("PUNCT", "&"),
            ("IDENT", "owner"),
            ("PUNCT", "{"),
        ],
    )
    if binary_match_idx is None:
        raise AssertionError("flow.rs: missing `report.binary = match &owner` block in update()")
    binary_match_end = _rust_match_balanced(update_body, binary_match_idx + 7, "{", "}")
    binary_match = update_body[binary_match_idx + 8 : binary_match_end]
    npm_arm_head = _find_rust_subseq(
        binary_match,
        [("IDENT", "Owner"), ("PUNCT", "::"), ("IDENT", "Npm")],
    )
    if npm_arm_head is None:
        raise AssertionError("flow.rs: missing Owner::Npm arm in `report.binary = match &owner`")
    arrow_idx = _find_rust_subseq(
        binary_match, [("PUNCT", "="), ("PUNCT", ">")], start=npm_arm_head
    )
    if (
        arrow_idx is None
        or arrow_idx + 2 >= len(binary_match)
        or binary_match[arrow_idx + 2].text != "{"
    ):
        raise AssertionError("flow.rs: expected block arm for Owner::Npm in update()")
    arm_end = _rust_match_balanced(binary_match, arrow_idx + 2, "{", "}")
    npm_arm = binary_match[arrow_idx + 3 : arm_end]

    if _find_rust_subseq(npm_arm, [("IDENT", "npm_install")]) is not None:
        raise AssertionError(
            "flow.rs: Owner::Npm must call npm_upgrade with verified bytes, not npm_install"
        )

    verified_let = _find_rust_subseq(
        npm_arm,
        [
            ("IDENT", "let"),
            ("IDENT", None),
            ("PUNCT", "="),
            ("IDENT", "verified_asset"),
            ("PUNCT", "("),
        ],
    )
    if verified_let is None:
        raise AssertionError(
            "flow.rs: Owner::Npm must bind the result of verified_asset(...) before npm_upgrade"
        )
    archive_var = npm_arm[verified_let + 1].text
    verified_args, verified_close = _split_rust_args(npm_arm, verified_let + 4)
    if verified_close + 1 >= len(npm_arm) or npm_arm[verified_close + 1].text != "?":
        raise AssertionError("flow.rs: verified_asset(...) in Owner::Npm must propagate errors (?)")
    if len(verified_args) != 4:
        raise AssertionError(
            f"flow.rs: expected 4 arguments to verified_asset in Owner::Npm, "
            f"found {len(verified_args)}"
        )
    asset_arg_idx = _find_rust_subseq(
        verified_args[2],
        [("IDENT", "format"), ("PUNCT", "!"), ("PUNCT", "("), ("STRING", "npm-{release}.tgz")],
    )
    if asset_arg_idx is None:
        raise AssertionError(
            'flow.rs: Owner::Npm must authenticate &format!("npm-{release}.tgz") via verified_asset'
        )
    if _find_rust_subseq(verified_args[3], [("IDENT", "signing_pub")]) is None:
        raise AssertionError("flow.rs: Owner::Npm must pass signing_pub to verified_asset")

    upgrade_call = _find_rust_subseq(npm_arm, [("IDENT", "npm_upgrade"), ("PUNCT", "(")])
    if upgrade_call is None:
        raise AssertionError("flow.rs: missing npm_upgrade(...) call in Owner::Npm")
    upgrade_args, upgrade_close = _split_rust_args(npm_arm, upgrade_call + 1)
    if upgrade_close + 1 >= len(npm_arm) or npm_arm[upgrade_close + 1].text != "?":
        raise AssertionError("flow.rs: npm_upgrade(...) in Owner::Npm must propagate errors (?)")
    if len(upgrade_args) < 2 or [tok.text for tok in upgrade_args[1]] != ["&", archive_var]:
        raise AssertionError(
            f"flow.rs: npm_upgrade must receive &{archive_var} produced by verified_asset"
        )
    if not (verified_let < upgrade_call):
        raise AssertionError(
            "flow.rs: verified_asset must authenticate npm-{release}.tgz before npm_upgrade"
        )
    admit_idx = _find_rust_subseq(
        npm_arm, [("IDENT", "admit"), ("PUNCT", "("), ("IDENT", "release"), ("PUNCT", ")")]
    )
    if admit_idx is None or not (verified_let < admit_idx < upgrade_call):
        raise AssertionError(
            "flow.rs: admit(release)? must run after verified_asset and before npm_upgrade"
        )

    # 2. verified_asset() must verify signature, exact tag, and manifest checksum before returning.
    _, va_body = _extract_rust_fn_span(tokens, "verified_asset")
    checksums_urls_idx = _find_rust_subseq(
        va_body,
        [("IDENT", "release"), ("PUNCT", "::"), ("IDENT", "checksums_urls")],
    )
    if checksums_urls_idx is None:
        raise AssertionError("flow.rs: verified_asset must resolve release::checksums_urls")

    sig_with_key = _find_rust_subseq(
        va_body,
        [("IDENT", "release"), ("PUNCT", "::"), ("IDENT", "verify_checksum_signature_with_key")],
    )
    sig_default = _find_rust_subseq(
        va_body,
        [("IDENT", "release"), ("PUNCT", "::"), ("IDENT", "verify_checksum_signature")],
    )
    if sig_with_key is None or sig_default is None:
        raise AssertionError(
            "flow.rs: verified_asset must verify checksum signature with both override key "
            "and embedded default key"
        )
    sig_fail_closed = _find_rust_subseq(
        va_body,
        [
            ("IDENT", "verified"),
            ("PUNCT", "."),
            ("IDENT", "map_err"),
            ("PUNCT", "("),
        ],
    )
    if sig_fail_closed is None:
        raise AssertionError(
            "flow.rs: verified_asset must return an error when signature verification fails"
        )
    sig_map_close = _rust_match_balanced(va_body, sig_fail_closed + 3, "(", ")")
    if sig_map_close + 1 >= len(va_body) or va_body[sig_map_close + 1].text != "?":
        raise AssertionError(
            "flow.rs: verified_asset signature verification map_err must propagate with `?`"
        )
    sig_check_end = sig_map_close + 1

    # Must fetch manifest and signature before signature verification.
    manifest_fetch = _find_rust_subseq(
        va_body,
        [("IDENT", "fetch"), ("PUNCT", "("), ("PUNCT", "&"), ("IDENT", "checksums_url")],
    )
    sig_fetch = _find_rust_subseq(
        va_body,
        [("IDENT", "fetch"), ("PUNCT", "("), ("PUNCT", "&"), ("IDENT", "signature_url")],
    )
    if manifest_fetch is None or sig_fetch is None:
        raise AssertionError(
            "flow.rs: verified_asset must fetch both checksums_url and signature_url"
        )

    # Exact single `# scribe-release <tag>` tag binding.
    tag_fmt_idx = _find_rust_subseq(
        va_body,
        [
            ("IDENT", "format"),
            ("PUNCT", "!"),
            ("PUNCT", "("),
            ("STRING", "# scribe-release {}"),
            ("PUNCT", ","),
            ("IDENT", "release"),
            ("PUNCT", "."),
            ("IDENT", "tag"),
            ("PUNCT", "("),
            ("PUNCT", ")"),
            ("PUNCT", ")"),
        ],
    )
    tag_prefix_idx = next(
        (
            idx
            for idx, tok in enumerate(va_body)
            if tok.kind == "STRING"
            and tok.text.startswith('b"')
            and _rust_string_value(tok) == "# scribe-release "
        ),
        None,
    )
    tag_uniqueness_idx = _find_rust_subseq(
        va_body,
        [
            ("IDENT", "identities"),
            ("PUNCT", "."),
            ("IDENT", "next"),
            ("PUNCT", "("),
            ("PUNCT", ")"),
            ("PUNCT", "!"),
            ("PUNCT", "="),
            ("IDENT", "Some"),
            ("PUNCT", "("),
            ("IDENT", "tag"),
            ("PUNCT", "."),
            ("IDENT", "as_bytes"),
            ("PUNCT", "("),
            ("PUNCT", ")"),
            ("PUNCT", ")"),
            ("PUNCT", "|"),
            ("PUNCT", "|"),
            ("IDENT", "identities"),
            ("PUNCT", "."),
            ("IDENT", "next"),
            ("PUNCT", "("),
            ("PUNCT", ")"),
            ("PUNCT", "."),
            ("IDENT", "is_some"),
            ("PUNCT", "("),
            ("PUNCT", ")"),
        ],
    )
    if tag_fmt_idx is None or tag_prefix_idx is None or tag_uniqueness_idx is None:
        raise AssertionError(
            "flow.rs: verified_asset must enforce exact single `# scribe-release <tag>` binding"
        )

    checksum_lookup = _find_rust_subseq(
        va_body,
        [("IDENT", "release"), ("PUNCT", "::"), ("IDENT", "checksum_for_asset")],
    )
    if checksum_lookup is None:
        raise AssertionError("flow.rs: verified_asset must call release::checksum_for_asset")

    binary_fetch = _find_rust_subseq(
        va_body,
        [("IDENT", "fetch"), ("PUNCT", "("), ("PUNCT", "&"), ("IDENT", "binary_url")],
    )
    if binary_fetch is None:
        raise AssertionError("flow.rs: verified_asset must fetch binary_url")

    digest_check = _find_rust_subseq(
        va_body,
        [
            ("IDENT", "scribe_store"),
            ("PUNCT", "::"),
            ("IDENT", "digest"),
            ("PUNCT", "::"),
            ("IDENT", "bytes_sha256"),
        ],
    )
    if digest_check is None:
        raise AssertionError(
            "flow.rs: verified_asset must verify downloaded bytes with bytes_sha256"
        )
    mismatch_guard = _find_rust_subseq(
        va_body,
        [("PUNCT", "!"), ("PUNCT", "="), ("IDENT", "expected"), ("PUNCT", "{")],
        start=digest_check,
    )
    if mismatch_guard is None:
        raise AssertionError(
            "flow.rs: verified_asset must compare bytes_sha256 against expected manifest checksum"
        )

    if not (manifest_fetch < sig_with_key and sig_fetch < sig_with_key):
        raise AssertionError(
            "flow.rs: verified_asset must fetch manifest and signature before verifying signature"
        )
    if not (
        sig_check_end < tag_fmt_idx
        and tag_uniqueness_idx < checksum_lookup < binary_fetch < digest_check
    ):
        raise AssertionError(
            "flow.rs: verified_asset steps must run in order: signature verify -> tag binding -> "
            "checksum lookup -> binary fetch -> digest verify"
        )


def check_update_child(child_text):
    """Assert Supervised::npm_install installs --offline from a staged verified archive."""
    tokens = _rust_code_tokens(child_text)
    impl_body = _extract_rust_impl_span(tokens, "Children", "Supervised")
    params, fn_body = _extract_rust_fn_span(impl_body, "npm_install")

    # Find the byte-slice archive parameter name (skipping &self).
    comma_idx = next((idx for idx, tok in enumerate(params) if tok.text == ","), None)
    if comma_idx is None or comma_idx + 1 >= len(params):
        raise AssertionError("child.rs: Supervised::npm_install missing archive parameter")
    archive_param = params[comma_idx + 1].text

    stage_call = _find_rust_subseq(
        fn_body,
        [
            ("IDENT", "scribe_store"),
            ("PUNCT", "::"),
            ("IDENT", "with_package_archive"),
            ("PUNCT", "("),
            ("IDENT", archive_param),
            ("PUNCT", ","),
            ("PUNCT", "|"),
            ("IDENT", None),
            ("PUNCT", "|"),
            ("PUNCT", "{"),
        ],
    )
    if stage_call is None:
        raise AssertionError(
            "child.rs: Supervised::npm_install must stage the verified archive with "
            "scribe_store::with_package_archive"
        )
    path_param = fn_body[stage_call + 7].text
    closure_open = stage_call + 9
    closure_close = _rust_match_balanced(fn_body, closure_open, "{", "}")
    call_close = _rust_match_balanced(fn_body, stage_call + 3, "(", ")")
    closure_body = fn_body[closure_open + 1 : closure_close]

    # Propagate staging error fail-closed.
    map_err_idx = _find_rust_subseq(
        fn_body, [("PUNCT", "."), ("IDENT", "map_err"), ("PUNCT", "(")], start=call_close + 1
    )
    if map_err_idx is None:
        raise AssertionError(
            "child.rs: Supervised::npm_install must map and propagate with_package_archive errors"
        )
    map_err_close = _rust_match_balanced(fn_body, map_err_idx + 2, "(", ")")
    if map_err_close + 1 >= len(fn_body) or fn_body[map_err_close + 1].text != "?":
        raise AssertionError(
            "child.rs: Supervised::npm_install must propagate with_package_archive errors via `?`"
        )

    # Require `args(["install", "-g", "--offline", ...])` inside the closure.
    args_call = _find_rust_subseq(
        closure_body,
        [("PUNCT", "."), ("IDENT", "args"), ("PUNCT", "("), ("PUNCT", "[")],
    )
    if args_call is None:
        raise AssertionError(
            "child.rs: Supervised::npm_install must pass npm args array inside staging closure"
        )
    args_end = _rust_match_balanced(closure_body, args_call + 3, "[", "]")
    arg_literals = [
        _rust_string_value(tok)
        for tok in closure_body[args_call + 4 : args_end]
        if tok.kind == "STRING"
    ]
    for required_flag in ("install", "-g", "--offline"):
        if required_flag not in arg_literals:
            raise AssertionError(
                f"child.rs: Supervised::npm_install missing required npm arg {required_flag!r}"
            )

    # Must install the staged path parameter, never a remote package name or URL.
    staged_arg = _find_rust_subseq(
        closure_body,
        [
            ("PUNCT", "."),
            ("IDENT", "arg"),
            ("PUNCT", "("),
            ("IDENT", path_param),
            ("PUNCT", ")"),
        ],
    )
    if staged_arg is None:
        raise AssertionError(
            f"child.rs: Supervised::npm_install must pass staged archive `.arg({path_param})`"
        )
    for tok in closure_body:
        if tok.kind == "STRING":
            val = _rust_string_value(tok)
            if val.startswith(("http://", "https://", "@orbit-tools/")):
                raise AssertionError(
                    f"child.rs: Supervised::npm_install must not install remote spec {val!r}"
                )
        elif tok.kind == "IDENT" and tok.text == "NPM_PACKAGE":
            raise AssertionError(
                "child.rs: Supervised::npm_install must not pass NPM_PACKAGE instead of archive"
            )

    # supervise() must run inside the staging closure, never outside it.
    supervise_in_closure = _find_rust_subseq(closure_body, [("IDENT", "supervise"), ("PUNCT", "(")])
    if supervise_in_closure is None:
        raise AssertionError(
            "child.rs: Supervised::npm_install must call supervise() inside with_package_archive"
        )
    outside_before = fn_body[:stage_call]
    outside_after = fn_body[call_close + 1 :]
    if (
        _find_rust_subseq(outside_before, [("IDENT", "supervise"), ("PUNCT", "(")]) is not None
        or _find_rust_subseq(outside_after, [("IDENT", "supervise"), ("PUNCT", "(")]) is not None
    ):
        raise AssertionError(
            "child.rs: Supervised::npm_install must not call supervise() outside staging closure"
        )


class DownloadAuthContractTests(unittest.TestCase):
    """Cross-surface download-authentication contract checks and negative mutation tests."""

    @classmethod
    def setUpClass(cls):
        cls.signing_pub = SIGNING_PUB_PATH.read_text(encoding="utf-8")
        cls.npm_signing_pub = NPM_SIGNING_PUB_PATH.read_text(encoding="utf-8")
        cls.install_sh = INSTALL_SH_PATH.read_text(encoding="utf-8")
        cls.npm_installer = NPM_INSTALLER_PATH.read_text(encoding="utf-8")
        cls.readme = README_PATH.read_text(encoding="utf-8")
        cls.flow_rs = UPDATE_FLOW_PATH.read_text(encoding="utf-8")
        cls.child_rs = UPDATE_CHILD_PATH.read_text(encoding="utf-8")

    def test_clean_tree_satisfies_all_download_auth_contracts(self):
        check_install_sh(self.install_sh, self.signing_pub)
        check_npm_installer(self.npm_installer, self.signing_pub, self.npm_signing_pub)
        check_readme_bootstrap(self.readme)
        check_update_flow(self.flow_rs)
        check_update_child(self.child_rs)

    def test_install_sh_rejects_mutated_guards(self):
        sig_verify_block = (
            'openssl dgst -sha256 -verify "$signing_pub" \\\n'
            '  -signature "$scratch/scribe-checksums.txt.sig" \\\n'
            '  "$scratch/scribe-checksums.txt" >/dev/null 2>&1 ||\n'
            '  fail "release checksum signature verification failed for scribe-checksums.txt"'
        )
        tag_block = (
            "awk -v tag=\"$version\" '\n"
            '  /^# scribe-release / { count++; valid = ($0 == "# scribe-release " tag) }\n'
            "  END { exit !(count == 1 && valid) }\n"
            "' \"$scratch/scribe-checksums.txt\" ||\n"
            '  fail "signed release tag mismatch or missing tag in an older list. '
            'Nothing was replaced."'
        )
        ack_gate_block = (
            '  [ "${SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE:-}" = "1" ] ||\n'
            '    fail "set SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1 '
            'to trust it"\n'
        )
        manifest_download = (
            'download "$release_url/scribe-checksums.txt" "$scratch/scribe-checksums.txt"\n'
        )
        sig_download = (
            'download "$release_url/scribe-checksums.txt.sig" "$scratch/scribe-checksums.txt.sig"\n'
        )
        binary_download = 'download "$release_url/$asset" "$scratch/scribe"\n'
        checksum_compare = (
            '[ "${actual%% *}" = "$expected" ] || fail "SHA-256 mismatch for $asset"\n'
        )
        digest_failure = 'fail "missing signed checksum for $asset"\n'
        # Narrow fixture (STD-04 §R5): only the commands check_install_sh
        # inspects, in order, so negative cases exercise the guard without
        # making live installer indentation part of the contract. The live
        # installer is still checked as-is by
        # test_clean_tree_satisfies_all_download_auth_contracts.
        fixture = (
            "#!/bin/sh\n"
            "set -eu\n"
            "fail() {\n"
            "  printf 'scribe installer: %s\\n' \"$*\" >&2\n"
            "  exit 1\n"
            "}\n"
            "download() {\n"
            "  curl --disable --fail --silent --show-error --location --retry 3 \\\n"
            "    --proto '=https' --proto-redir '=https' --output \"$2\" \"$1\" ||\n"
            '    fail "could not download $1"\n'
            "}\n"
            'signing_pub="$scratch/release-signing.pub"\n'
            'if [ -n "${SCRIBE_RELEASE_PUBLIC_KEY_FILE:-}" ]; then\n'
            + ack_gate_block
            + '  cat "$SCRIBE_RELEASE_PUBLIC_KEY_FILE" >"$signing_pub"\n'
            "else\n"
            "  cat >\"$signing_pub\" <<'SIGNING_PUB'\n"
            + self.signing_pub.strip()
            + "\nSIGNING_PUB\n"
            "fi\n" + manifest_download + sig_download + sig_verify_block + "\n" + tag_block + "\n"
            "expected=$(awk -v asset=\"$asset\" '\n"
            "  /^# scribe-release / { next }\n"
            "  NF != 2 || length($1) != 64 { bad = 1 }\n"
            "  $2 == asset { digest = $1 }\n"
            '  END { if (bad || digest == "") exit 1; print digest }\n'
            "' \"$scratch/scribe-checksums.txt\") || "
            + digest_failure
            + binary_download
            + checksum_compare
            + 'install -m 0755 "$scratch/scribe" "$staged"\n'
        )
        check_install_sh(fixture, self.signing_pub)

        # Indenting continuations without changing the parsed commands must
        # still pass: installer indentation is not the contract.
        reindented_sig_block = sig_verify_block.replace("\n  ", "\n    ")
        reindented_tag_block = tag_block.replace('\n  fail "', '\n    fail "', 1)
        whitespace_variant = fixture.replace(sig_verify_block, reindented_sig_block, 1).replace(
            tag_block, reindented_tag_block, 1
        )
        self.assertNotEqual(whitespace_variant, fixture)
        self.assertEqual(parse_shell_commands(whitespace_variant), parse_shell_commands(fixture))
        check_install_sh(whitespace_variant, self.signing_pub)

        # Only parse these handlers. No fixture shell code runs.
        handler = """case $? in
  1) exit 2 ;;
  2) echo malformed >&2; exit 2 ;;
  3) fail "duplicate" ;;
  4) fail "invalid" ;;
  *) exit 1 ;;
esac
"""
        self.assertIn(digest_failure, fixture)
        check_install_sh(fixture.replace(digest_failure, handler), self.signing_pub)

        def digest_mutation(label, replacement):
            return (
                label,
                fixture.replace(digest_failure, replacement),
                "signed checksum extraction must fail closed",
            )

        mutations = (
            digest_mutation("continuing middle arm", handler.replace('fail "duplicate"', ":")),
            digest_mutation("successful default", handler.replace("exit 1", "exit 0")),
            digest_mutation("no default", handler.replace("  *) exit 1 ;;\n", "")),
            digest_mutation("literal star", handler.replace("*)", "'*')")),
            digest_mutation("conditional exit", handler.replace("exit 1", "false && exit 1")),
            digest_mutation("subshell exit", handler.replace("exit 1", "(exit 1; :)")),
            digest_mutation(
                "nested handler can continue",
                handler.replace("exit 1", "case $? in 5) exit 1 ;; *) : ;; esac"),
            ),
            digest_mutation("later unrelated fail", "case $? in *) : ;; esac\n"),
            (
                "dropped openssl verify",
                fixture.replace(sig_verify_block, "", 1),
                "missing openssl dgst -sha256 -verify",
            ),
            (
                "signature failure ignored",
                fixture.replace(
                    'fail "release checksum signature verification failed for scribe-checksums.txt"',
                    "true",
                    1,
                ),
                "must fail closed",
            ),
            (
                "wrong embedded key",
                fixture.replace("MIIBojANBgkqhkiG9w0BAQEFAAOCAY8A", "AAAA", 1),
                "embedded SIGNING_PUB does not match",
            ),
            (
                "dropped override ack gate",
                fixture.replace(ack_gate_block, "", 1),
                "ACKNOWLEDGE_TRUST_CHANGE=1 fail-closed",
            ),
            (
                "dropped .sig download",
                fixture.replace(sig_download, "", 1),
                "missing download of scribe-checksums.txt.sig",
            ),
            (
                "dropped tag binding",
                fixture.replace(tag_block, "", 1),
                "missing exact single `# scribe-release <version>`",
            ),
            (
                "weakened tag count check",
                fixture.replace("count == 1 && valid", "valid", 1),
                "missing exact single `# scribe-release <version>`",
            ),
            (
                "binary download before verify",
                fixture.replace(binary_download, "", 1).replace(
                    manifest_download, binary_download + manifest_download, 1
                ),
                "auth steps must run in order",
            ),
            (
                "unsigned sidecar download",
                fixture.replace(
                    binary_download,
                    'download "$release_url/$asset.sha256" "$scratch/scribe.sha256"\n'
                    + binary_download,
                    1,
                ),
                "unsigned .sha256 sidecar",
            ),
            (
                "dropped binary checksum compare",
                fixture.replace(checksum_compare, "", 1),
                "missing fail-closed SHA-256 comparison",
            ),
            (
                "dropped https proto-redir",
                fixture.replace("--proto-redir '=https'", "", 1),
                "--proto-redir '=https'",
            ),
        )
        for label, mutated, pattern in mutations:
            with self.subTest(mutation=label):
                self.assertNotEqual(
                    mutated, fixture, f"mutation {label!r} did not alter the fixture"
                )
                with self.assertRaisesRegex(AssertionError, pattern):
                    check_install_sh(mutated, self.signing_pub)

    def test_npm_installer_rejects_mutated_guards(self):
        mutations = (
            (
                "dropped crypto.verify",
                self.npm_installer.replace(
                    "if (!crypto.verify('sha256', manifest, publicKey, signature)) {\n"
                    "    throw new Error('release checksum signature verification failed');\n"
                    "  }",
                    "",
                    1,
                ),
                self.npm_signing_pub,
                "missing fail-closed `if \\(!crypto\\.verify",
            ),
            (
                "inverted crypto.verify",
                self.npm_installer.replace("!crypto.verify(", "crypto.verify(", 1),
                self.npm_signing_pub,
                "missing fail-closed `if \\(!crypto\\.verify",
            ),
            (
                "dropped bundled publicKey default",
                self.npm_installer.replace(
                    "publicKey = fs.readFileSync(path.join(__dirname, 'release-signing.pub')),",
                    "publicKey = null,",
                    1,
                ),
                self.npm_signing_pub,
                "default publicKey to bundled release-signing.pub",
            ),
            (
                "mismatched bundled public key",
                self.npm_installer,
                self.npm_signing_pub.replace("MIIBojAN", "AAAAAAAA", 1),
                "npm/scripts/release-signing.pub does not match",
            ),
            (
                "dropped tag binding guard",
                self.npm_installer.replace(
                    "if (tags.length !== 1 || tags[0] !== '# scribe-release ' + version) {\n"
                    "    throw new Error('missing or mismatched signed release tag; "
                    "nothing was installed');\n"
                    "  }",
                    "",
                    1,
                ),
                self.npm_signing_pub,
                "missing exact single `# scribe-release <version>`",
            ),
            (
                "weakened tag length check",
                self.npm_installer.replace("tags.length !== 1 || ", "", 1),
                self.npm_signing_pub,
                "missing exact single `# scribe-release <version>`",
            ),
            (
                "dropped signed entry digest match",
                self.npm_installer.replace(
                    "if (entries.get(asset) !== digest) {\n"
                    "    throw new Error('signed checksum mismatch for ' + asset);\n"
                    "  }",
                    "",
                    1,
                ),
                self.npm_signing_pub,
                "missing fail-closed signed manifest digest match",
            ),
            (
                "binary fetched before crypto.verify",
                self.npm_installer.replace(
                    "const binary = await fetchAsset(fetch, binaryUrl, MAX_BINARY_BYTES);\n",
                    "",
                    1,
                ).replace(
                    "const manifestUrl = new URL('scribe-checksums.txt', binaryUrl).href;",
                    "const binary = await fetchAsset(fetch, binaryUrl, MAX_BINARY_BYTES);\n"
                    "  const manifestUrl = new URL('scribe-checksums.txt', binaryUrl).href;",
                    1,
                ),
                self.npm_signing_pub,
                "auth steps must run in order",
            ),
            (
                "dropped verifyBinary call",
                self.npm_installer.replace("verifyBinary(asset, binary, checksumText);\n", "", 1),
                self.npm_signing_pub,
                "missing verifyBinary",
            ),
        )
        for label, mutated, bundled_key, pattern in mutations:
            with self.subTest(mutation=label):
                self.assertTrue(
                    mutated != self.npm_installer or bundled_key != self.npm_signing_pub,
                    f"mutation {label!r} did not alter inputs",
                )
                with self.assertRaisesRegex(AssertionError, pattern):
                    check_npm_installer(mutated, self.signing_pub, bundled_key)

    def test_readme_bootstrap_rejects_mutated_guards(self):
        openssl_line = (
            '  openssl dgst -sha256 -verify "$SCRIBE_BOOTSTRAP_KEY" '
            '-signature "$work/scribe-checksums.txt.sig" "$work/scribe-checksums.txt"\n'
        )
        tag_block = (
            "  awk -v tag=\"$tag\" '\n"
            '    /^# scribe-release / { count++; valid = ($0 == "# scribe-release " tag) }\n'
            "    END { exit !(count == 1 && valid) }\n"
            "  ' \"$work/scribe-checksums.txt\" || { echo 'Missing or mismatched signed release "
            "tag' >&2; exit 1; }\n"
        )
        signed_prefix = (
            "  signed=$(awk -v asset=install.sh '\n"
            "    /^# scribe-release / { next }\n"
            "    NF != 2 || length($1) != 64 || $1 !~ /^[0-9a-f]+$/ ||\n"
            '      $2 !~ /^[A-Za-z0-9._-]+$/ || $0 != ($1 "  " $2) || seen[$2]++ { bad = 1 }\n'
            "    $2 == asset { digest = $1 }\n"
            '    END { if (bad || digest == "") exit 1; print digest }\n'
            "  ' \"$work/scribe-checksums.txt\") || "
        )
        signed_block = signed_prefix + "{ echo 'Invalid signed installer identity' >&2; exit 1; }\n"
        cmp_line = (
            '  [ "${actual%% *}" = "$signed" ] || { echo \'Installer signed digest mismatch\' '
            ">&2; exit 1; }\n"
        )
        for snippet in (openssl_line, tag_block, signed_block, cmp_line):
            self.assertIn(snippet, self.readme)

        handler = "case $? in 1) exit 1 ;; *) echo invalid >&2; exit 2 ;; esac\n"
        check_readme_bootstrap(self.readme.replace(signed_block, signed_prefix + handler, 1))

        # Positive standalone / explicit-handler variants (inert text only).
        openssl_cmd = openssl_line.strip()
        check_readme_bootstrap(
            self.readme.replace(
                openssl_line,
                f"  {openssl_cmd} || {{ echo 'Signature failed' >&2; exit 1; }}\n",
                1,
            )
        )
        check_readme_bootstrap(
            self.readme.replace(
                openssl_line,
                "  ( true; )\n"
                '  case "$tag" in\n'
                "    (v*) true ;;\n"
                "    *) false ;;\n"
                "  esac\n" + openssl_line,
                1,
            )
        )
        flat_readme = self.readme.replace("```sh\n(\n", "```sh\n", 1).replace(
            '  sh "$work/install.sh" "$tag"\n)\n',
            '  sh "$work/install.sh" "$tag"\n',
            1,
        )
        self.assertNotEqual(flat_readme, self.readme)
        check_readme_bootstrap(flat_readme)

        mutations = (
            (
                "signed digest default can continue",
                self.readme.replace(
                    signed_block, signed_prefix + handler.replace("exit 2", ":"), 1
                ),
                "signed digest extraction must fail closed",
            ),
            (
                "signed digest exit outside handler",
                self.readme.replace(
                    signed_block, signed_prefix + "{ echo invalid; }; true || exit 1\n", 1
                ),
                "signed digest extraction must fail closed",
            ),
            (
                "openssl handler can continue",
                self.readme.replace(
                    openssl_line,
                    openssl_line.rstrip() + " || case $? in 1) : ;; *) exit 1 ;; esac\n",
                ),
                "must not suppress failures",
            ),
            (
                "openssl in if condition",
                self.readme.replace(
                    openssl_line,
                    f"  if {openssl_cmd}; then echo verified; fi\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in elif condition",
                self.readme.replace(
                    openssl_line,
                    f"  if false; then\n    true\n  elif {openssl_cmd}; then\n"
                    "    echo verified\n  fi\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in if body",
                self.readme.replace(
                    openssl_line,
                    f"  if true; then\n    {openssl_cmd}\n  fi\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in while condition",
                self.readme.replace(
                    openssl_line,
                    f"  while {openssl_cmd}; do echo verified; break; done\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in until condition",
                self.readme.replace(
                    openssl_line,
                    f"  until {openssl_cmd}; do echo retrying; break; done\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in for loop body",
                self.readme.replace(
                    openssl_line,
                    f"  for _ in 1; do\n    {openssl_cmd}\n  done\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in case arm",
                self.readme.replace(
                    openssl_line,
                    f'  case "$tag" in\n    v*) {openssl_cmd} ;;\n  esac\n',
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in brace group with || true",
                self.readme.replace(
                    openssl_line,
                    f"  {{ {openssl_cmd}; }} || true\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in nested subshell with || true",
                self.readme.replace(
                    openssl_line,
                    f"  ( {openssl_cmd}; ) || true\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl in nested subshell without semicolon",
                self.readme.replace(
                    openssl_line,
                    f"  ( {openssl_cmd} ) || true\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl after &&",
                self.readme.replace(
                    openssl_line,
                    f"  true && {openssl_cmd}\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl after ||",
                self.readme.replace(
                    openssl_line,
                    f"  false || {openssl_cmd}\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "openssl after pipe",
                self.readme.replace(
                    openssl_line,
                    f"  true | {openssl_cmd}\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "outer subshell followed by || true",
                self.readme.replace(
                    '  sh "$work/install.sh" "$tag"\n)\n',
                    '  sh "$work/install.sh" "$tag"\n) || true\n',
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "outer subshell followed by redirect and &&",
                self.readme.replace(
                    '  sh "$work/install.sh" "$tag"\n)\n',
                    '  sh "$work/install.sh" "$tag"\n) 2>/dev/null && echo done\n',
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "set -eu and openssl both inside if body",
                flat_readme.replace("  set -eu\n", "  if true; then\n    set -eu\n", 1).replace(
                    openssl_line,
                    openssl_line + "  fi\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "unsigned digest only (no openssl, tag, or signed check)",
                self.readme.replace(openssl_line, "", 1)
                .replace(tag_block, "", 1)
                .replace(signed_block, "", 1)
                .replace(cmp_line, "", 1),
                "unsigned digest alone is insufficient",
            ),
            (
                "curl pipe to sh",
                self.readme + "\n```sh\ncurl -fsSL https://example.invalid/install.sh | sh\n```\n",
                "must never pipe downloaded install.sh",
            ),
            (
                "dropped set -eu",
                self.readme.replace("  set -eu\n", "", 1),
                "must run `set -eu`",
            ),
            (
                "dropped SCRIBE_BOOTSTRAP_KEY guard",
                self.readme.replace(
                    '  : "${SCRIBE_BOOTSTRAP_KEY:?Set the path to an independently trusted '
                    'release key}"\n',
                    "",
                    1,
                ),
                "must require SCRIBE_BOOTSTRAP_KEY",
            ),
            (
                "key overwritten from download",
                self.readme.replace(
                    "  tag=vX.Y.Z\n",
                    '  tag=vX.Y.Z\n  SCRIBE_BOOTSTRAP_KEY="$url/release-signing.pub"\n',
                    1,
                ),
                "must not assign SCRIBE_BOOTSTRAP_KEY",
            ),
            (
                "dropped openssl verify",
                self.readme.replace(openssl_line, "", 1),
                "must verify scribe-checksums.txt.sig",
            ),
            (
                "openssl failure suppressed",
                self.readme.replace(
                    openssl_line,
                    openssl_line.rstrip("\n") + " || true\n",
                    1,
                ),
                "must not suppress failures",
            ),
            (
                "dropped tag binding",
                self.readme.replace(tag_block, "", 1),
                "exact single `# scribe-release <tag>`",
            ),
            (
                "dropped signed digest extraction",
                self.readme.replace(signed_block, "", 1),
                "must extract signed install.sh digest",
            ),
            (
                "dropped signed digest compare",
                self.readme.replace(cmp_line, "", 1),
                "must compare actual installer SHA-256 against \\$signed",
            ),
            (
                "sh install.sh before signed compare",
                self.readme.replace(cmp_line, "", 1).replace(
                    '  sh "$work/install.sh" "$tag"\n',
                    '  sh "$work/install.sh" "$tag"\n' + cmp_line,
                    1,
                ),
                "bootstrap checks must run in order",
            ),
            (
                "added second unverified install.sh block",
                self.readme + '\n```sh\nsh "$work/install.sh" v0.5.0\n```\n',
                "must run `set -eu`",
            ),
        )
        for label, mutated, pattern in mutations:
            with self.subTest(mutation=label):
                self.assertNotEqual(
                    mutated, self.readme, f"mutation {label!r} did not alter README"
                )
                with self.assertRaisesRegex(AssertionError, pattern):
                    check_readme_bootstrap(mutated)

    def test_update_flow_rejects_mutated_guards(self):
        mutations = (
            (
                "bypassed verified_asset in Owner::Npm",
                self.flow_rs.replace(
                    '                let archive = verified_asset(\n'
                    '                    children,\n'
                    '                    release,\n'
                    '                    &format!("npm-{release}.tgz"),\n'
                    '                    signing_pub()?.as_deref(),\n'
                    '                )?;\n',
                    '                let archive = Vec::new();\n',
                    1,
                ),
                "must bind the result of verified_asset",
            ),
            (
                "wrong asset name in Owner::Npm",
                self.flow_rs.replace(
                    '&format!("npm-{release}.tgz")',
                    '&format!("other-{release}.tgz")',
                    1,
                ),
                "npm-\\{release\\}\\.tgz",
            ),
            (
                "npm_upgrade passed wrong variable",
                self.flow_rs.replace(
                    "npm_upgrade(\n                    children,\n                    &archive,",
                    "npm_upgrade(\n                    children,\n                    &[],",
                    1,
                ),
                "npm_upgrade must receive &archive",
            ),
            (
                "dropped verified_asset error propagation",
                self.flow_rs.replace(
                    '                    signing_pub()?.as_deref(),\n                )?;',
                    '                    signing_pub()?.as_deref(),\n                );',
                    1,
                ),
                "must propagate errors",
            ),
            (
                "dropped signature verification call",
                self.flow_rs.replace(
                    "release::verify_checksum_signature(&manifest, &signature)",
                    "Ok(())",
                    1,
                ),
                "verify checksum signature",
            ),
            (
                "dropped signature map_err propagation",
                self.flow_rs.replace(
                    '    verified.map_err(|message| CommandError::Update {\n'
                    '        code: "checksum_signature_mismatch",\n'
                    '        message: format!("{message}; nothing was replaced"),\n'
                    '    })?;',
                    '    let _ = verified;',
                    1,
                ),
                "must return an error when signature verification fails",
            ),
            (
                "dropped tag uniqueness check",
                self.flow_rs.replace(" || identities.next().is_some()", "", 1),
                "exact single `# scribe-release <tag>`",
            ),
            (
                "dropped tag binding block",
                self.flow_rs.replace(
                    '    let tag = format!("# scribe-release {}", release.tag());',
                    '    let tag = String::new();',
                    1,
                ),
                "exact single `# scribe-release <tag>`",
            ),
            (
                "dropped checksum_for_asset",
                self.flow_rs.replace(
                    "let expected = release::checksum_for_asset(&manifest, &asset)"
                    ".map_err(failed)?;",
                    "let expected = String::new();",
                    1,
                ),
                "checksum_for_asset",
            ),
            (
                "dropped bytes_sha256 check",
                self.flow_rs.replace(
                    "if scribe_store::digest::bytes_sha256(&binary) != expected {",
                    "if false {",
                    1,
                ),
                "bytes_sha256",
            ),
            (
                "binary fetched before signature verify",
                self.flow_rs.replace(
                    "    let binary = fetch(&binary_url, BINARY_CAP)?;\n", "", 1
                ).replace(
                    "    let manifest = fetch(&checksums_url, METADATA_CAP)?;",
                    "    let binary = fetch(&binary_url, BINARY_CAP)?;\n"
                    "    let manifest = fetch(&checksums_url, METADATA_CAP)?;",
                    1,
                ),
                "verified_asset steps must run in order",
            ),
        )
        for label, mutated, pattern in mutations:
            with self.subTest(mutation=label):
                self.assertNotEqual(
                    mutated, self.flow_rs, f"mutation {label!r} did not alter flow.rs"
                )
                with self.assertRaisesRegex(AssertionError, pattern):
                    check_update_flow(mutated)

    def test_update_child_rejects_mutated_guards(self):
        mutations = (
            (
                "dropped --offline flag",
                self.child_rs.replace('"--offline", ', "", 1),
                "missing required npm arg '--offline'",
            ),
            (
                "dropped with_package_archive staging",
                self.child_rs.replace(
                    "scribe_store::with_package_archive(archive, |path| {\n"
                    "            command\n"
                    '                .args(["install", "-g", "--offline", "--no-audit"])\n'
                    "                .arg(path);\n"
                    "            self.environment(&mut command, &[BASE_ENV, NETWORK_ENV, NPM_ENV]);\n"
                    "            supervise(command, NPM_DEADLINE, STDOUT_CAP).map(|_| ())\n"
                    "        })\n"
                    '        .map_err(|error| ChildError::Failed('
                    'format!("staging the verified package: {error}")))?',
                    'command.args(["install", "-g", "--offline"]).arg("@orbit-tools/scribe");\n'
                    "        self.environment(&mut command, &[BASE_ENV, NETWORK_ENV, NPM_ENV]);\n"
                    "        supervise(command, NPM_DEADLINE, STDOUT_CAP).map(|_| ())",
                    1,
                ),
                "with_package_archive",
            ),
            (
                "remote package name instead of staged path",
                self.child_rs.replace(".arg(path);", '.arg("@orbit-tools/scribe");', 1),
                "must pass staged archive",
            ),
            (
                "supervise moved outside staging closure",
                self.child_rs.replace(
                    "            supervise(command, NPM_DEADLINE, STDOUT_CAP).map(|_| ())\n",
                    "            Ok(())\n",
                    1,
                ).replace(
                    'format!("staging the verified package: {error}")))?',
                    'format!("staging the verified package: {error}")))?;\n'
                    "        supervise(command, NPM_DEADLINE, STDOUT_CAP).map(|_| ())",
                    1,
                ),
                "must call supervise\\(\\) inside with_package_archive",
            ),
            (
                "dropped staging error propagation",
                self.child_rs.replace(
                    'format!("staging the verified package: {error}")))?',
                    'format!("staging the verified package: {error}")))',
                    1,
                ),
                "propagate with_package_archive errors via",
            ),
        )
        for label, mutated, pattern in mutations:
            with self.subTest(mutation=label):
                self.assertNotEqual(
                    mutated, self.child_rs, f"mutation {label!r} did not alter child.rs"
                )
                with self.assertRaisesRegex(AssertionError, pattern):
                    check_update_child(mutated)


if __name__ == "__main__":
    unittest.main()
