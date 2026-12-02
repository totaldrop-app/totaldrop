#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Unit tests for check_gradle_verification.py (#457, #672)."""

from __future__ import annotations

import io
import os
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

from check_gradle_verification import (
    _parse_properties,
    check_gradle_wrapper,
    check_verification_metadata,
    main,
)

SAMPLE_SHA256_A = "5b28389b6ce6c651f4b04d7d190462e436afca9282d16c2c646ca416fd9e2747"
SAMPLE_SHA256_B = "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3f7f29d18e3d9702b4c8e1234"
SAMPLE_SHA256_C = "3a7bd3e2360a3d29eea436fcfb7e44c735d117c42d1c1835420b6b9942dd4f1b"

VALID_WRAPPER = f"""distributionBase=GRADLE_USER_HOME
distributionPath=wrapper/dists
zipStoreBase=GRADLE_USER_HOME
zipStorePath=wrapper/dists
distributionUrl=https\\://services.gradle.org/distributions/gradle-9.9.3-all.zip
distributionSha256Sum={SAMPLE_SHA256_A}
"""

VALID_METADATA = f"""<?xml version="1.0" encoding="UTF-8"?>
<verification-metadata xmlns="https://schema.gradle.org/dependency-verification">
   <configuration>
      <verify-metadata>true</verify-metadata>
      <verify-signatures>false</verify-signatures>
      <trusted-artifacts>
         <trust group="io.flutter" regex="false"/>
      </trusted-artifacts>
   </configuration>
   <components>
      <component group="androidx.camera" name="camera-core" version="1.4.2">
         <artifact name="camera-core-1.4.2.aar">
            <sha256 value="{SAMPLE_SHA256_A}"/>
         </artifact>
         <artifact name="camera-core-1.4.2.module">
            <sha256 value="{SAMPLE_SHA256_B}"/>
         </artifact>
      </component>
      <component group="io.github.zxing-cpp" name="android" version="3.1.1">
         <artifact name="android-3.1.1.aar">
            <sha256 value="{SAMPLE_SHA256_C}"/>
         </artifact>
      </component>
   </components>
</verification-metadata>
"""


def _write_android_fixture(
    root: str,
    wrapper_text: str | None = VALID_WRAPPER,
    metadata_text: str | None = None,
) -> tuple[str, str]:
    wrapper_path = os.path.join(root, "gradle", "wrapper", "gradle-wrapper.properties")
    metadata_path = os.path.join(root, "gradle", "verification-metadata.xml")
    os.makedirs(os.path.dirname(wrapper_path), exist_ok=True)
    if wrapper_text is not None:
        with open(wrapper_path, "w", encoding="utf-8") as fh:
            fh.write(wrapper_text)
    if metadata_text is not None:
        with open(metadata_path, "w", encoding="utf-8") as fh:
            fh.write(metadata_text)
    return wrapper_path, metadata_path


class CheckGradleVerificationTest(unittest.TestCase):
    def test_valid_wrapper_passes_and_invalid_wrapper_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            wrapper_path, _ = _write_android_fixture(tmp, VALID_WRAPPER)
            self.assertEqual(check_gradle_wrapper(wrapper_path), [])

            # HTTP distributionUrl must fail.
            http_wrapper = VALID_WRAPPER.replace("https\\://", "http\\://")
            _write_android_fixture(tmp, http_wrapper)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertEqual(len(errors), 1)
            self.assertIn("https://services.gradle.org/distributions/", errors[0])

            # Missing distributionSha256Sum must fail.
            no_sha = "\n".join(
                line for line in VALID_WRAPPER.splitlines() if not line.startswith("distributionSha256Sum")
            )
            _write_android_fixture(tmp, no_sha)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertEqual(len(errors), 1)
            self.assertIn("missing distributionSha256Sum", errors[0])

            # Degenerate all-zero checksum must fail.
            zero_sha = VALID_WRAPPER.replace(SAMPLE_SHA256_A, "0" * 64)
            _write_android_fixture(tmp, zero_sha)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertEqual(len(errors), 1)
            self.assertIn("invalid distributionSha256Sum", errors[0])

    def test_properties_parser_differentials_and_single_pass_unescape(self) -> None:
        # Single-pass unescaping: `\\:` stays `\:` (not `:`), and even trailing `\\` is literal `\`.
        props, errs = _parse_properties("a=foo\\\\:bar\nb=trail\\\\\n", "test.properties")
        self.assertEqual(errs, [])
        self.assertEqual(props["a"], r"foo\:bar")
        self.assertEqual(props["b"], "trail\\")

        with tempfile.TemporaryDirectory() as tmp:
            # Whitespace-separated override (`distributionUrl http://...`) must be detected
            # as BOTH a duplicate key AND an invalid HTTP URL.
            ws_override = VALID_WRAPPER + "distributionUrl http://evil.example/gradle-9.9.3-all.zip\n"
            wrapper_path, _ = _write_android_fixture(tmp, ws_override)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(any("duplicate property key 'distributionUrl'" in e for e in errors))
            self.assertTrue(any("evil.example" in e for e in errors))

            # Form-feed (\f) whitespace separator must NOT split lines like str.splitlines().
            ff_override = VALID_WRAPPER + "distributionUrl\fhttp://evil-ff.example/gradle.zip\n"
            _write_android_fixture(tmp, ff_override)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(any("duplicate property key 'distributionUrl'" in e for e in errors))
            self.assertTrue(any("evil-ff.example" in e for e in errors))

            # Duplicate key even with identical valid values fails closed.
            dup_valid = VALID_WRAPPER + f"distributionSha256Sum={SAMPLE_SHA256_A}\n"
            _write_android_fixture(tmp, dup_valid)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(any("duplicate property key 'distributionSha256Sum'" in e for e in errors))

            # Trailing backslash line continuation fails closed.
            continuation = (
                "distributionUrl=https\\://services.gradle.org/distributions/\\\n"
                "gradle-9.9.3-all.zip\n"
                f"distributionSha256Sum={SAMPLE_SHA256_A}\n"
            )
            _write_android_fixture(tmp, continuation)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(any("line continuation" in e for e in errors))

            # \uXXXX escape in key or value fails closed.
            unicode_key = (
                "distribution\\u0055rl=https\\://services.gradle.org/distributions/gradle-9.9.3-all.zip\n"
                f"distributionSha256Sum={SAMPLE_SHA256_A}\n"
            )
            _write_android_fixture(tmp, unicode_key)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(any("\\uXXXX" in e for e in errors))

            # Malformed bare non-comment line without separator fails closed.
            malformed = VALID_WRAPPER + "stray_bare_token\n"
            _write_android_fixture(tmp, malformed)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(any("malformed non-comment line" in e for e in errors))

            # Escaped trailing newline (`\n`) inside value must NOT pass \Z regexes.
            trailing_nl_sha = VALID_WRAPPER.replace(SAMPLE_SHA256_A, SAMPLE_SHA256_A + r"\n")
            _write_android_fixture(tmp, trailing_nl_sha)
            errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(any("invalid distributionSha256Sum" in e for e in errors))

            # Non-UTF-8 file returns clean error instead of uncaught UnicodeDecodeError.
            with open(wrapper_path, "wb") as fh:
                fh.write(b"\xff\xfe\x00\x01")
            errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(any("failed to read file" in e for e in errors))

    def test_missing_metadata_allowed_unless_required(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            _, meta_path = _write_android_fixture(tmp, VALID_WRAPPER, metadata_text=None)
            present, count, errors = check_verification_metadata(meta_path, require_present=False)
            self.assertFalse(present)
            self.assertEqual(count, 0)
            self.assertEqual(errors, [])

            present, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertFalse(present)
            self.assertTrue(any("missing" in e for e in errors))

            out = io.StringIO()
            err = io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                rc_optional = main(["--android-dir", tmp])
                rc_required = main(["--android-dir", tmp, "--require-metadata"])
            self.assertEqual(rc_optional, 0)
            self.assertIn("Gradle wrapper checksum ok", out.getvalue())
            self.assertEqual(rc_required, 1)
            self.assertIn("missing", err.getvalue())

    def test_valid_metadata_and_required_components_and_also_trust(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            with_also = VALID_METADATA.replace(
                f'<sha256 value="{SAMPLE_SHA256_C}"/>',
                f'<sha256 value="{SAMPLE_SHA256_C}"><also-trust value="{SAMPLE_SHA256_B}"/></sha256>',
            )
            _, meta_path = _write_android_fixture(tmp, VALID_WRAPPER, with_also)
            present, count, errors = check_verification_metadata(
                meta_path,
                require_present=True,
                require_components=("androidx.camera:camera-core", "io.github.zxing-cpp:android"),
            )
            self.assertTrue(present)
            self.assertEqual(count, 2)
            self.assertEqual(errors, [])

            # Invalid <also-trust> under <sha256> must fail.
            bad_also = VALID_METADATA.replace(
                f'<sha256 value="{SAMPLE_SHA256_C}"/>',
                f'<sha256 value="{SAMPLE_SHA256_C}"><also-trust value="{"0" * 64}"/></sha256>',
            )
            _write_android_fixture(tmp, VALID_WRAPPER, bad_also)
            _, _, errors = check_verification_metadata(
                meta_path,
                require_present=True,
                require_components=("io.github.zxing-cpp:android",),
            )
            self.assertTrue(any("invalid <also-trust" in e for e in errors))
            self.assertTrue(any("io.github.zxing-cpp:android" in e and "not SHA-256 verified" in e for e in errors))

            # Trailing newline inside sha256 attribute value must fail (\Z anchor).
            nl_sha = VALID_METADATA.replace(
                f'<sha256 value="{SAMPLE_SHA256_C}"/>',
                f'<sha256 value="{SAMPLE_SHA256_C}&#10;"/>',
            )
            _write_android_fixture(tmp, VALID_WRAPPER, nl_sha)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("invalid <sha256" in e for e in errors))

            # Missing required component fails.
            _write_android_fixture(tmp, VALID_WRAPPER, VALID_METADATA)
            _, _, errors = check_verification_metadata(
                meta_path,
                require_components=("androidx.lifecycle:lifecycle-runtime-ktx",),
            )
            self.assertEqual(len(errors), 1)
            self.assertIn("androidx.lifecycle:lifecycle-runtime-ktx", errors[0])

            # Required component bypassed by <trusted-artifacts> fails.
            _, _, errors = check_verification_metadata(
                meta_path,
                require_components=("io.flutter:flutter_embedding_release",),
            )
            self.assertTrue(any("bypassed by <trusted-artifacts>" in e for e in errors))

            out = io.StringIO()
            with redirect_stdout(out):
                rc = main(
                    [
                        "--android-dir",
                        tmp,
                        "--require-metadata",
                        "--require-component",
                        "io.github.zxing-cpp:android",
                    ]
                )
            self.assertEqual(rc, 0)
            self.assertIn("2 components SHA-256 pinned", out.getvalue())

    def test_rejects_duplicate_xml_sections_and_still_audits_all_occurrences(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            # Duplicate <verify-metadata> where second sets false.
            dup_vm = VALID_METADATA.replace(
                "<verify-metadata>true</verify-metadata>",
                "<verify-metadata>true</verify-metadata><verify-metadata>false</verify-metadata>",
            )
            _, meta_path = _write_android_fixture(tmp, VALID_WRAPPER, dup_vm)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("duplicate <verify-metadata>" in e for e in errors))
            self.assertTrue(any("<verify-metadata> must be set to true" in e for e in errors))

            # Duplicate <configuration> where second disables verify-metadata.
            dup_cfg = VALID_METADATA.replace(
                "</configuration>",
                "</configuration><configuration><verify-metadata>false</verify-metadata></configuration>",
            )
            _write_android_fixture(tmp, VALID_WRAPPER, dup_cfg)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("duplicate <configuration>" in e for e in errors))
            self.assertTrue(any("<verify-metadata> must be set to true" in e for e in errors))

            # Duplicate <trusted-artifacts> where second adds a catch-all wildcard.
            dup_ta = VALID_METADATA.replace(
                "</trusted-artifacts>",
                '</trusted-artifacts><trusted-artifacts><trust group=".*" regex="true"/></trusted-artifacts>',
            )
            _write_android_fixture(tmp, VALID_WRAPPER, dup_ta)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("duplicate <trusted-artifacts>" in e for e in errors))
            self.assertTrue(any("overly broad" in e for e in errors))

            # Duplicate <components> where second hides an MD5-only component.
            dup_comps = VALID_METADATA.replace(
                "</components>",
                "</components><components>"
                '<component group="com.evil" name="sneaky" version="1.0">'
                '<artifact name="sneaky-1.0.jar"><md5 value="d41d8cd98f00b204e9800998ecf8427e"/></artifact>'
                "</component></components>",
            )
            _write_android_fixture(tmp, VALID_WRAPPER, dup_comps)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("duplicate <components>" in e for e in errors))
            self.assertTrue(any("com.evil:sneaky:1.0" in e and "missing <sha256>" in e for e in errors))

    def test_rejects_catchall_trusted_keys_and_duplicate_trusted_keys(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            # Direct catch-all <trusted-key group=".*" regex="true"/>.
            bad_tk = VALID_METADATA.replace(
                "</configuration>",
                '<trusted-keys><trusted-key id="AAAAAAAAAAAAAAAA" group=".*" regex="true"/></trusted-keys></configuration>',
            )
            _, meta_path = _write_android_fixture(tmp, VALID_WRAPPER, bad_tk)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("<trusted-keys>[0]/<trusted-key>[0]" in e and "overly broad" in e for e in errors))

            # Nested <trusting group=".*" regex="true"/> inside <trusted-key>.
            bad_trusting = VALID_METADATA.replace(
                "</configuration>",
                '<trusted-keys><trusted-key id="AAAAAAAAAAAAAAAA">'
                '<trusting group=".*" regex="true"/>'
                "</trusted-key></trusted-keys></configuration>",
            )
            _write_android_fixture(tmp, VALID_WRAPPER, bad_trusting)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("<trusting>[0]" in e and "overly broad" in e for e in errors))

            # Duplicate <trusted-keys> section is rejected AND still audited.
            dup_tk = VALID_METADATA.replace(
                "</configuration>",
                '<trusted-keys><trusted-key id="AAAAAAAAAAAAAAAA" group="androidx.camera"/></trusted-keys>'
                '<trusted-keys><trusted-key id="BBBBBBBBBBBBBBBB" group=".*" regex="true"/></trusted-keys>'
                "</configuration>",
            )
            _write_android_fixture(tmp, VALID_WRAPPER, dup_tk)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("duplicate <trusted-keys>" in e for e in errors))
            self.assertTrue(any("<trusted-keys>[1]/<trusted-key>[0]" in e and "overly broad" in e for e in errors))

            # Narrow <trusted-key> passes.
            good_tk = VALID_METADATA.replace(
                "</configuration>",
                '<trusted-keys><trusted-key id="AAAAAAAAAAAAAAAA" group="androidx.camera"/></trusted-keys></configuration>',
            )
            _write_android_fixture(tmp, VALID_WRAPPER, good_tk)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertEqual(errors, [])

    def test_rejects_dtd_weak_hashes_disabled_verify_metadata_catchall_trust_and_sanitizes_output(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            # DTD / XXE payload rejected before XML parsing.
            dtd_xml = '<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe "boom">]><verification-metadata/>'
            _, meta_path = _write_android_fixture(tmp, VALID_WRAPPER, dtd_xml)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("DTD/ENTITY" in e for e in errors))

            # verify-metadata=false rejected.
            bad_cfg = VALID_METADATA.replace(
                "<verify-metadata>true</verify-metadata>",
                "<verify-metadata>false</verify-metadata>",
            )
            _write_android_fixture(tmp, VALID_WRAPPER, bad_cfg)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("<verify-metadata> must be set to true" in e for e in errors))

            # Catch-all regex group=".*" rejected.
            catchall = VALID_METADATA.replace(
                '<trust group="io.flutter" regex="false"/>',
                '<trust group=".*" regex="true"/>',
            )
            _write_android_fixture(tmp, VALID_WRAPPER, catchall)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("overly broad" in e for e in errors))

            # MD5-only artifact rejected.
            md5_only = VALID_METADATA.replace(
                f'<sha256 value="{SAMPLE_SHA256_C}"/>',
                '<md5 value="d41d8cd98f00b204e9800998ecf8427e"/>',
            )
            _write_android_fixture(tmp, VALID_WRAPPER, md5_only)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("missing <sha256>" in e for e in errors))

            # All-zero placeholder SHA-256 rejected.
            zero_hash = VALID_METADATA.replace(SAMPLE_SHA256_C, "0" * 64)
            _write_android_fixture(tmp, VALID_WRAPPER, zero_hash)
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("invalid <sha256" in e for e in errors))

            # Control/Bidi characters in URL and XML attributes are sanitized in error output.
            dirty_wrapper = VALID_WRAPPER.replace(
                "https\\://services.gradle.org/distributions/gradle-9.9.3-all.zip",
                "http\\://evil\x1b[31m\u202e.example/gradle.zip",
            )
            wrapper_path, _ = _write_android_fixture(tmp, dirty_wrapper, VALID_METADATA)
            w_errors = check_gradle_wrapper(wrapper_path)
            self.assertTrue(w_errors)
            self.assertNotIn("\x1b", w_errors[0])
            self.assertNotIn("\u202e", w_errors[0])
            self.assertIn("\\u001b", w_errors[0])
            self.assertIn("\\u202e", w_errors[0])

            # Non-UTF-8 metadata file handled cleanly.
            with open(meta_path, "wb") as fh:
                fh.write(b"\xff\xfe\x00\x01")
            _, _, errors = check_verification_metadata(meta_path, require_present=True)
            self.assertTrue(any("failed to read file" in e for e in errors))

    def test_repo_gradle_wrapper_passes(self) -> None:
        out = io.StringIO()
        err = io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            rc = main([])
        self.assertEqual(rc, 0, msg=err.getvalue())


if __name__ == "__main__":
    unittest.main()
