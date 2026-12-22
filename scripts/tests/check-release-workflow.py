#!/usr/bin/env python3
"""Verify .github/workflows/release.yml and release-note extraction (STD-16 R2-R7, STD-05 R1)."""

import fnmatch
import hashlib
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW_PATH = ROOT / ".github/workflows/release.yml"
EXTRACTOR_PATH = ROOT / "scripts/extract-release-note.py"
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


if __name__ == "__main__":
    unittest.main()
