#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Verify Android Gradle wrapper checksum and dependency verification metadata (#457, #672).

Checks two Gradle supply-chain controls under `app/android/`:
  1. `gradle/wrapper/gradle-wrapper.properties`:
     - `distributionUrl` must use HTTPS on `services.gradle.org/distributions/`.
     - `distributionSha256Sum` must be a valid non-degenerate 64-hex SHA-256 digest.
  2. `gradle/verification-metadata.xml` (validated whenever present, or required
     when `--require-metadata` or `--require-component` is passed):
     - Rejects XML DTD / entity declarations before parsing.
     - Requires `<verify-metadata>true</verify-metadata>`.
     - Rejects catch-all `<trusted-artifacts>` rules (empty or wildcard `.*` group).
     - Requires every `<component>` / `<artifact>` entry to pin a valid,
       non-degenerate `<sha256>` checksum (rejecting MD5/SHA-1-only entries).
     - With `--require-component group:name` (repeatable), verifies that the
       artifact is pinned under `<components>` and not bypassed via
       `<trusted-artifacts>`.
"""

from __future__ import annotations

import argparse
import os
import re
import sys
import xml.etree.ElementTree as ET

SHA256_HEX_RE = re.compile(r"\A[0-9a-fA-F]{64}\Z")
GRADLE_DIST_URL_RE = re.compile(
    r"\Ahttps://services\.gradle\.org/distributions/gradle-[A-Za-z0-9._-]+\.zip\Z"
)
ALLOWED_XML_NAMESPACES = frozenset(
    {
        "",
        "https://schema.gradle.org/dependency-verification",
        "http://schema.gradle.org/dependency-verification",
    }
)
DTD_OR_ENTITY_RE = re.compile(r"<!\s*(DOCTYPE|ENTITY)\b", re.IGNORECASE)
CATCHALL_REGEX_PATTERNS = frozenset(
    {
        ".*",
        ".+",
        "^.*$",
        "^.+$",
        "^.*",
        ".*$",
        "^.+.?$",
        "[\\s\\S]*",
        "[\\s\\S]+",
    }
)
_BIDI_CODEPOINTS = frozenset(
    {
        0x061C,
        0x200E,
        0x200F,
        0x202A,
        0x202B,
        0x202C,
        0x202D,
        0x202E,
        0x2066,
        0x2067,
        0x2068,
        0x2069,
    }
)
_JAVA_PROP_WHITESPACE = (" ", "\t", "\f")
_JAVA_PROP_SIMPLE_ESCAPES = {"t": "\t", "n": "\n", "r": "\r", "f": "\f"}


def _sanitize_label(text: str) -> str:
    """Escape ASCII/C1 control and Unicode Bidi characters before terminal output."""
    out: list[str] = []
    for ch in text:
        cp = ord(ch)
        if cp < 0x20 or 0x7F <= cp <= 0x9F or cp in _BIDI_CODEPOINTS:
            out.append(f"\\u{cp:04x}")
        else:
            out.append(ch)
    return "".join(out)


def _is_valid_sha256(value: str) -> bool:
    if not SHA256_HEX_RE.match(value):
        return False
    # Reject degenerate placeholders such as 64 zeros or repeated 2-nibble patterns.
    return len(set(value.lower())) > 2


def _parse_properties(text: str, safe_path: str) -> tuple[dict[str, str], list[str]]:
    """Parse Java `.properties` matching `java.util.Properties.load()` splitting.

    Uses single-pass backslash unescaping and fails closed on duplicate keys,
    line continuations (odd trailing backslashes), `\\uXXXX` escapes, or
    malformed non-comment lines without a key-value separator.
    """
    props: dict[str, str] = {}
    errors: list[str] = []

    for line_no, raw_line in enumerate(re.split(r"\r\n|\r|\n", text), start=1):
        n = len(raw_line)
        i = 0
        while i < n and raw_line[i] in _JAVA_PROP_WHITESPACE:
            i += 1
        if i >= n or raw_line[i] in ("#", "!"):
            continue

        # Scan key until first unescaped '=', ':', ' ', '\t', or '\f'.
        key_chars: list[str] = []
        line_error = False
        while i < n:
            ch = raw_line[i]
            if ch == "\\":
                if i + 1 >= n:
                    errors.append(
                        f"{safe_path}:{line_no}: trailing backslash line continuation is not allowed"
                    )
                    line_error = True
                    break
                nxt = raw_line[i + 1]
                if nxt == "u":
                    errors.append(
                        f"{safe_path}:{line_no}: \\uXXXX unicode escapes are not allowed in gradle-wrapper.properties"
                    )
                    line_error = True
                    break
                key_chars.append(_JAVA_PROP_SIMPLE_ESCAPES.get(nxt, nxt))
                i += 2
            elif ch in ("=", ":") or ch in _JAVA_PROP_WHITESPACE:
                break
            else:
                key_chars.append(ch)
                i += 1

        if line_error:
            continue

        key = "".join(key_chars)
        if not key:
            errors.append(f"{safe_path}:{line_no}: malformed property line (empty key)")
            continue
        if i >= n:
            errors.append(
                f"{safe_path}:{line_no}: malformed non-comment line (missing key-value separator)"
            )
            continue

        # Consume Java Properties key-value separator: optional whitespace,
        # at most one '=' or ':', then optional whitespace.
        explicit_sep = False
        while i < n and raw_line[i] in _JAVA_PROP_WHITESPACE:
            i += 1
        if i < n and raw_line[i] in ("=", ":"):
            explicit_sep = True
            i += 1
            while i < n and raw_line[i] in _JAVA_PROP_WHITESPACE:
                i += 1
        if not explicit_sep and i >= n:
            errors.append(
                f"{safe_path}:{line_no}: malformed non-comment line (missing value after key {_sanitize_label(key)!r})"
            )
            continue

        # Single-pass unescape for value.
        val_chars: list[str] = []
        while i < n:
            ch = raw_line[i]
            if ch == "\\":
                if i + 1 >= n:
                    errors.append(
                        f"{safe_path}:{line_no}: trailing backslash line continuation is not allowed"
                    )
                    line_error = True
                    break
                nxt = raw_line[i + 1]
                if nxt == "u":
                    errors.append(
                        f"{safe_path}:{line_no}: \\uXXXX unicode escapes are not allowed in gradle-wrapper.properties"
                    )
                    line_error = True
                    break
                val_chars.append(_JAVA_PROP_SIMPLE_ESCAPES.get(nxt, nxt))
                i += 2
            else:
                val_chars.append(ch)
                i += 1

        if line_error:
            continue

        val = "".join(val_chars)
        if key in props:
            errors.append(
                f"{safe_path}:{line_no}: duplicate property key {_sanitize_label(key)!r}"
            )
        # Keep last value (matching java.util.Properties.load()) so an invalid
        # overriding value is also reported by downstream checks.
        props[key] = val

    return props, errors


def check_gradle_wrapper(wrapper_props_path: str) -> list[str]:
    """Validate `gradle-wrapper.properties` HTTPS URL and SHA-256 checksum."""
    safe_path = _sanitize_label(wrapper_props_path)
    if not os.path.isfile(wrapper_props_path):
        return [f"{safe_path}: file not found"]
    try:
        with open(wrapper_props_path, "r", encoding="utf-8") as fh:
            raw_text = fh.read()
    except (OSError, UnicodeDecodeError) as exc:
        return [f"{safe_path}: failed to read file ({_sanitize_label(str(exc))})"]

    props, errors = _parse_properties(raw_text, safe_path)

    dist_url = props.get("distributionUrl", "")
    if not dist_url:
        errors.append(f"{safe_path}: missing distributionUrl")
    elif not GRADLE_DIST_URL_RE.match(dist_url):
        errors.append(
            f"{safe_path}: distributionUrl must point to "
            f"https://services.gradle.org/distributions/gradle-*.zip "
            f"(got {_sanitize_label(dist_url)})"
        )

    sha256 = props.get("distributionSha256Sum", "")
    if not sha256:
        errors.append(f"{safe_path}: missing distributionSha256Sum (#457)")
    elif not _is_valid_sha256(sha256):
        errors.append(
            f"{safe_path}: invalid distributionSha256Sum {_sanitize_label(sha256)!r} "
            f"(expected non-degenerate 64-hex SHA-256 digest)"
        )
    return errors


def _split_tag(tag: str) -> tuple[str, str]:
    if tag.startswith("{") and "}" in tag:
        ns, local = tag[1:].split("}", 1)
        return ns, local
    return "", tag


def _is_catchall_group(group: str, is_regex: bool) -> bool:
    stripped = group.strip()
    if not stripped:
        return True
    if not is_regex:
        return stripped == "*"
    if stripped in CATCHALL_REGEX_PATTERNS:
        return True
    try:
        compiled = re.compile(stripped)
    except re.error:
        return False
    # Reject regexes that match completely unrelated synthetic Maven groups.
    return bool(
        compiled.fullmatch("com.example.untrusted")
        and compiled.fullmatch("io.github.zxing-cpp")
        and compiled.fullmatch("androidx.camera")
    )


def _trust_matches_component(
    trust_attrs: dict[str, str], group: str, name: str
) -> bool:
    is_regex = trust_attrs.get("regex", "false").strip().lower() == "true"
    t_group = trust_attrs.get("group", "")
    t_name = trust_attrs.get("name", "")
    if is_regex:
        try:
            group_ok = bool(re.fullmatch(t_group, group)) if t_group else True
            name_ok = bool(re.fullmatch(t_name, name)) if t_name else True
        except re.error:
            return False
        return group_ok and name_ok
    group_ok = (t_group == group) if t_group else True
    name_ok = (t_name == name) if t_name else True
    return group_ok and name_ok


def _audit_trust_attrs(
    attrs: dict[str, str],
    safe_path: str,
    label: str,
    errors: list[str],
) -> None:
    group = attrs.get("group", "")
    is_regex = attrs.get("regex", "false").strip().lower() == "true"
    if is_regex:
        for attr_name in ("group", "name", "version", "file"):
            pat = attrs.get(attr_name, "")
            if pat:
                try:
                    re.compile(pat)
                except re.error as exc:
                    errors.append(
                        f"{safe_path}: {label} invalid regex "
                        f"for {attr_name}: {_sanitize_label(str(exc))}"
                    )
    if _is_catchall_group(group, is_regex):
        errors.append(
            f"{safe_path}: {label} uses overly broad "
            f"group={_sanitize_label(group)!r} (regex={is_regex})"
        )


def check_verification_metadata(
    metadata_path: str,
    *,
    require_present: bool = False,
    require_components: tuple[str, ...] | list[str] = (),
) -> tuple[bool, int, list[str]]:
    """Validate `gradle/verification-metadata.xml`.

    Returns `(present, component_count, errors)`.
    """
    safe_path = _sanitize_label(metadata_path)
    errors: list[str] = []

    parsed_required: list[tuple[str, str]] = []
    for coord in require_components:
        if ":" not in coord:
            errors.append(
                f"invalid --require-component {_sanitize_label(coord)!r} (expected group:name)"
            )
            continue
        req_group, req_name = coord.split(":", 1)
        if not req_group.strip() or not req_name.strip():
            errors.append(
                f"invalid --require-component {_sanitize_label(coord)!r} (expected group:name)"
            )
            continue
        parsed_required.append((req_group.strip(), req_name.strip()))

    if not os.path.isfile(metadata_path):
        if require_present or require_components:
            errors.append(
                f"{safe_path}: Gradle verification-metadata.xml is missing "
                f"(generate with ./gradlew --write-verification-metadata sha256 ...)"
            )
        return False, 0, errors

    try:
        with open(metadata_path, "r", encoding="utf-8") as fh:
            raw_xml = fh.read()
    except (OSError, UnicodeDecodeError) as exc:
        errors.append(f"{safe_path}: failed to read file ({_sanitize_label(str(exc))})")
        return True, 0, errors

    if DTD_OR_ENTITY_RE.search(raw_xml):
        errors.append(f"{safe_path}: XML DTD/ENTITY declarations are forbidden")
        return True, 0, errors

    try:
        root = ET.fromstring(raw_xml)
    except ET.ParseError as exc:
        errors.append(f"{safe_path}: malformed XML ({_sanitize_label(str(exc))})")
        return True, 0, errors

    root_ns, root_local = _split_tag(root.tag)
    if root_local != "verification-metadata":
        errors.append(
            f"{safe_path}: expected root element <verification-metadata>, "
            f"got <{_sanitize_label(root_local)}>"
        )
        return True, 0, errors
    if root_ns not in ALLOWED_XML_NAMESPACES:
        errors.append(
            f"{safe_path}: unexpected XML namespace {_sanitize_label(root_ns)!r}"
        )

    def _iter_children(elem: ET.Element, local_name: str) -> list[ET.Element]:
        return [child for child in elem if _split_tag(child.tag)[1] == local_name]

    configs = _iter_children(root, "configuration")
    trust_rules: list[dict[str, str]] = []
    if not configs:
        errors.append(f"{safe_path}: missing <configuration> element")
    else:
        if len(configs) > 1:
            errors.append(
                f"{safe_path}: duplicate <configuration> elements "
                f"(found {len(configs)}, expected 1)"
            )
        for cfg_idx, config in enumerate(configs):
            verify_metas = _iter_children(config, "verify-metadata")
            if not verify_metas:
                errors.append(
                    f"{safe_path}: <configuration>[{cfg_idx}] <verify-metadata> must be set to true "
                    f"so POM/module metadata is verified"
                )
            else:
                if len(verify_metas) > 1:
                    errors.append(
                        f"{safe_path}: duplicate <verify-metadata> elements "
                        f"(found {len(verify_metas)}, expected 1)"
                    )
                for vm in verify_metas:
                    if (vm.text or "").strip().lower() != "true":
                        errors.append(
                            f"{safe_path}: <verify-metadata> must be set to true "
                            f"so POM/module metadata is verified"
                        )

            trusted_artifacts_list = _iter_children(config, "trusted-artifacts")
            if len(trusted_artifacts_list) > 1:
                errors.append(
                    f"{safe_path}: duplicate <trusted-artifacts> elements "
                    f"(found {len(trusted_artifacts_list)}, expected 1)"
                )
            for ta_idx, trusted_artifacts in enumerate(trusted_artifacts_list):
                for idx, trust in enumerate(_iter_children(trusted_artifacts, "trust")):
                    attrs = dict(trust.attrib)
                    trust_rules.append(attrs)
                    _audit_trust_attrs(
                        attrs,
                        safe_path,
                        f"<trusted-artifacts>[{ta_idx}]/<trust>[{idx}]",
                        errors,
                    )

            trusted_keys_list = _iter_children(config, "trusted-keys")
            if len(trusted_keys_list) > 1:
                errors.append(
                    f"{safe_path}: duplicate <trusted-keys> elements "
                    f"(found {len(trusted_keys_list)}, expected 1)"
                )
            for tk_sec_idx, trusted_keys in enumerate(trusted_keys_list):
                for idx, tk in enumerate(_iter_children(trusted_keys, "trusted-key")):
                    trustings = _iter_children(tk, "trusting")
                    if trustings:
                        if "group" in tk.attrib:
                            _audit_trust_attrs(
                                dict(tk.attrib),
                                safe_path,
                                f"<trusted-keys>[{tk_sec_idx}]/<trusted-key>[{idx}]",
                                errors,
                            )
                        for sub_idx, sub in enumerate(trustings):
                            _audit_trust_attrs(
                                dict(sub.attrib),
                                safe_path,
                                f"<trusted-keys>[{tk_sec_idx}]/<trusted-key>[{idx}]/<trusting>[{sub_idx}]",
                                errors,
                            )
                    else:
                        _audit_trust_attrs(
                            dict(tk.attrib),
                            safe_path,
                            f"<trusted-keys>[{tk_sec_idx}]/<trusted-key>[{idx}]",
                            errors,
                        )

    components_list = _iter_children(root, "components")
    verified_coords: set[tuple[str, str]] = set()
    component_count = 0
    if not components_list:
        errors.append(f"{safe_path}: missing <components> element")
    else:
        if len(components_list) > 1:
            errors.append(
                f"{safe_path}: duplicate <components> elements "
                f"(found {len(components_list)}, expected 1)"
            )
        for sec_idx, components_elem in enumerate(components_list):
            comp_elems = _iter_children(components_elem, "component")
            if not comp_elems:
                errors.append(
                    f"{safe_path}: <components>[{sec_idx}] contains no <component> entries"
                )
            for idx, comp in enumerate(comp_elems):
                component_count += 1
                group = comp.attrib.get("group", "").strip()
                name = comp.attrib.get("name", "").strip()
                version = comp.attrib.get("version", "").strip()
                coord_label = _sanitize_label(f"{group}:{name}:{version}")
                if not group or not name or not version:
                    errors.append(
                        f"{safe_path}: <components>[{sec_idx}]/<component>[{idx}] "
                        f"missing required group/name/version attributes"
                    )
                    continue
                artifacts = _iter_children(comp, "artifact")
                if not artifacts:
                    errors.append(
                        f"{safe_path}: component {coord_label} has no <artifact> entries"
                    )
                    continue
                comp_has_valid_sha256 = True
                for art in artifacts:
                    art_name = art.attrib.get("name", "").strip()
                    if not art_name:
                        errors.append(
                            f"{safe_path}: component {coord_label} has <artifact> without name"
                        )
                        comp_has_valid_sha256 = False
                        continue
                    safe_art = _sanitize_label(art_name)
                    sha_elems = _iter_children(art, "sha256")
                    if not sha_elems:
                        errors.append(
                            f"{safe_path}: {coord_label} ({safe_art}) "
                            f"missing <sha256> checksum (MD5/SHA-1 alone is rejected)"
                        )
                        comp_has_valid_sha256 = False
                        continue
                    for sha in sha_elems:
                        val = sha.attrib.get("value", "")
                        if not _is_valid_sha256(val):
                            errors.append(
                                f"{safe_path}: {coord_label} ({safe_art}) "
                                f"has invalid <sha256 value={_sanitize_label(val)!r}>"
                            )
                            comp_has_valid_sha256 = False
                        for also in _iter_children(sha, "also-trust"):
                            also_val = also.attrib.get("value", "")
                            if not _is_valid_sha256(also_val):
                                errors.append(
                                    f"{safe_path}: {coord_label} ({safe_art}) "
                                    f"has invalid <also-trust value={_sanitize_label(also_val)!r}>"
                                )
                                comp_has_valid_sha256 = False
                if comp_has_valid_sha256:
                    verified_coords.add((group, name))

    for req_group, req_name in parsed_required:
        safe_coord = _sanitize_label(f"{req_group}:{req_name}")
        if (req_group, req_name) not in verified_coords:
            errors.append(
                f"{safe_path}: required Maven component {safe_coord} is not SHA-256 verified in <components>"
            )
        for trust_attrs in trust_rules:
            if _trust_matches_component(trust_attrs, req_group, req_name):
                errors.append(
                    f"{safe_path}: required Maven component {safe_coord} must not be bypassed by <trusted-artifacts>"
                )

    return True, component_count, errors


def main(argv: list[str] | None = None) -> int:
    default_android_dir = os.path.normpath(
        os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "android")
    )
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--android-dir",
        default=default_android_dir,
        help="Path to the Android Gradle directory (default: app/android)",
    )
    parser.add_argument(
        "--require-metadata",
        action="store_true",
        help="Fail if gradle/verification-metadata.xml does not exist",
    )
    parser.add_argument(
        "--require-component",
        action="append",
        default=[],
        metavar="GROUP:NAME",
        help="Require this Maven component to be SHA-256 pinned in verification-metadata.xml",
    )
    args = parser.parse_args(argv)

    wrapper_path = os.path.join(
        args.android_dir, "gradle", "wrapper", "gradle-wrapper.properties"
    )
    metadata_path = os.path.join(
        args.android_dir, "gradle", "verification-metadata.xml"
    )

    errors = check_gradle_wrapper(wrapper_path)
    present, comp_count, meta_errors = check_verification_metadata(
        metadata_path,
        require_present=args.require_metadata,
        require_components=args.require_component,
    )
    errors.extend(meta_errors)

    if errors:
        for err in errors:
            print(f"FAIL: {err}", file=sys.stderr)
        return 1

    if present:
        print(
            f"Gradle verification ok: wrapper checksum verified and "
            f"{comp_count} components SHA-256 pinned in {_sanitize_label(metadata_path)}"
        )
    else:
        print(
            "Gradle wrapper checksum ok; gradle/verification-metadata.xml not yet present "
            "(pass --require-metadata once generated, #672)"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
