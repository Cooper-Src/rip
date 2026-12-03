#!/usr/bin/env python3
"""Add Debian alternatives for Qt package names changed after Ubuntu 24.04.

Ubuntu 24.04 packages the Qt 6 GUI and Widgets modules as
libqt6gui6t64/libqt6widgets6t64. Ubuntu 26.04 uses
libqt6gui6/libqt6widgets instead. A binary built on Noble must accept either
name so that the same .deb can be installed on both releases.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path, PurePosixPath

PACKAGE_ALTERNATIVES = {
    "libqt6gui6t64": "libqt6gui6",
    "libqt6widgets6t64": "libqt6widgets6",
}


def run(command: list[str], *, capture_output: bool = False) -> str:
    result = subprocess.run(
        command,
        check=True,
        text=True,
        stdout=subprocess.PIPE if capture_output else None,
        stderr=subprocess.PIPE if capture_output else None,
    )
    return result.stdout.strip() if capture_output else ""


def read_depends(control_text: str) -> tuple[int, int, str]:
    """Return the Depends field's line range and unfolded value."""
    lines = control_text.splitlines()
    for start, line in enumerate(lines):
        if line.startswith("Depends:"):
            end = start + 1
            values = [line.partition(":")[2].strip()]
            while end < len(lines) and lines[end][:1].isspace():
                values.append(lines[end].strip())
                end += 1
            return start, end, " ".join(value for value in values if value)
    raise ValueError("Debian control file has no Depends field")


def fold_field(name: str, value: str, width: int = 78) -> list[str]:
    """Fold a comma-separated Debian relationship field at word boundaries."""
    relationships = [part.strip() for part in value.split(",") if part.strip()]
    output: list[str] = []
    current = f"{name}:"

    for relationship in relationships:
        separator = " " if current == f"{name}:" else ", "
        candidate = current + separator + relationship
        if len(candidate) > width and current != f"{name}:":
            # The comma belongs to the relationship on the previous line.
            output.append(current + ",")
            current = " " + relationship
        else:
            current = candidate

    output.append(current)
    return output


def with_compatibility_alternatives(depends: str) -> tuple[str, dict[str, int]]:
    updated = depends
    changes: dict[str, int] = {}

    for old_name, new_name in PACKAGE_ALTERNATIVES.items():
        pattern = re.compile(
            rf"(?<![A-Za-z0-9.+-]){re.escape(old_name)}(\s*\([^)]*\))?"
            rf"(?![A-Za-z0-9.+-])"
        )
        replacements = 0

        def add_alternative(match: re.Match[str]) -> str:
            nonlocal replacements

            # Do not duplicate an alternative if the script is run again.
            tail = updated[match.end() :]
            existing = re.match(
                rf"\s*\|\s*{re.escape(new_name)}(\s*\([^)]*\))?",
                tail,
            )
            if existing:
                return match.group(0)

            replacements += 1
            constraint = match.group(1) or ""
            return f"{old_name}{constraint} | {new_name}{constraint}"

        updated, _ = pattern.subn(add_alternative, updated)
        changes[old_name] = replacements

    return updated, changes


def check_compatibility(depends: str) -> None:
    for old_name, new_name in PACKAGE_ALTERNATIVES.items():
        old_present = re.search(
            rf"(?<![A-Za-z0-9.+-]){re.escape(old_name)}(?![A-Za-z0-9.+-])",
            depends,
        ) is not None
        new_present = re.search(
            rf"(?<![A-Za-z0-9.+-]){re.escape(new_name)}(?![A-Za-z0-9.+-])",
            depends,
        ) is not None

        if old_present:
            alternative = re.compile(
                rf"(?<![A-Za-z0-9.+-]){re.escape(old_name)}(\s*\([^)]*\))?"
                rf"\s*\|\s*{re.escape(new_name)}(\s*\([^)]*\))?"
            )
            if not alternative.search(depends):
                raise ValueError(
                    f"Depends field is missing the compatible alternative: "
                    f"{old_name} | {new_name}"
                )
        elif not new_present:
            raise ValueError(
                f"Depends field is missing both supported Qt package names: "
                f"{old_name} / {new_name}"
            )


def check_runtime_payload(package: Path) -> None:
    """Reject zlib-ng development files in the end-user application package."""
    contents = run(
        ["dpkg-deb", "--contents", str(package)],
        capture_output=True,
    )
    forbidden: list[str] = []

    for line in contents.splitlines():
        fields = line.split()
        if not fields:
            continue

        package_path = PurePosixPath(fields[-1])
        parts = package_path.parts
        name = package_path.name
        is_zlib_header = (
            "include" in parts
            and name in {"zconf.h", "zlib.h", "zlib_name_mangling.h"}
        )
        is_zlib_static_library = name == "libz.a"
        is_zlib_pkgconfig = name == "zlib.pc" and "pkgconfig" in parts
        is_zlib_cmake_package = "cmake" in parts and "ZLIB" in parts

        if (
            is_zlib_header
            or is_zlib_static_library
            or is_zlib_pkgconfig
            or is_zlib_cmake_package
        ):
            forbidden.append(str(package_path))

    if forbidden:
        raise ValueError(
            "Package contains zlib-ng development files that do not belong "
            "in the RIP application package: "
            + ", ".join(forbidden)
            + ". Keep zlib-ng statically linked and disable its install rules."
        )


def normalize_package(package: Path, *, check_only: bool) -> bool:
    if not package.is_file() or package.suffix != ".deb":
        raise ValueError(f"Not a Debian package file: {package}")

    depends = run(
        ["dpkg-deb", "--field", str(package), "Depends"],
        capture_output=True,
    )
    depends = re.sub(r"\n[ \t]+", " ", depends)

    check_runtime_payload(package)

    if check_only:
        check_compatibility(depends)
        print(f"Dependency compatibility verified: {package}")
        return False

    updated, changes = with_compatibility_alternatives(depends)
    changed = any(changes.values())
    if not changed:
        # A package built on a newer Ubuntu release may already use the
        # non-t64 names. It needs no rewrite, but both module dependencies
        # must still be present.
        check_compatibility(depends)
        print(f"No Qt package-name rewrite needed: {package}")
        return False

    original_mode = stat.S_IMODE(package.stat().st_mode)
    with tempfile.TemporaryDirectory(prefix="rip-deb-", dir=package.parent) as temporary:
        root = Path(temporary) / "package-root"
        rebuilt = Path(temporary) / package.name

        run(["dpkg-deb", "--raw-extract", str(package), str(root)])
        control_path = root / "DEBIAN" / "control"
        control_text = control_path.read_text(encoding="utf-8")
        start, end, original_depends = read_depends(control_text)
        final_depends, final_changes = with_compatibility_alternatives(original_depends)
        if not any(final_changes.values()):
            check_compatibility(original_depends)
            print(f"Already compatible: {package}")
            return False

        lines = control_text.splitlines()
        control_fields = (
            lines[:start]
            + fold_field("Depends", final_depends)
            + lines[end:]
        )
        control_path.write_text("\n".join(control_fields) + "\n", encoding="utf-8")

        # Normalise the control directory mode and ownership when rebuilding.
        os.chmod(root / "DEBIAN", 0o755)
        run(["dpkg-deb", "--build", "--root-owner-group", str(root), str(rebuilt)])

        rebuilt_depends = run(
            ["dpkg-deb", "--field", str(rebuilt), "Depends"],
            capture_output=True,
        )
        rebuilt_depends = re.sub(r"\n[ \t]+", " ", rebuilt_depends)
        check_compatibility(rebuilt_depends)
        os.chmod(rebuilt, original_mode)
        os.replace(rebuilt, package)

    print(
        f"Updated {package}: "
        + ", ".join(
            f"{old} -> {old} | {new}"
            for old, new in PACKAGE_ALTERNATIVES.items()
            if changes.get(old, 0)
        )
    )
    return True


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="verify compatible Qt dependencies without modifying packages",
    )
    parser.add_argument("packages", nargs="+", type=Path, help=".deb package files")
    arguments = parser.parse_args()

    if shutil.which("dpkg-deb") is None:
        parser.error("dpkg-deb is required")

    try:
        for package in arguments.packages:
            normalize_package(package, check_only=arguments.check)
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        print(f"Debian package normalization failed: {error}", file=sys.stderr)
        return 1

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
