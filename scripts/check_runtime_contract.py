"""Check the runtime marker against one or more t81-vm contract files."""

import argparse
import json
from pathlib import Path


def read_version(path: Path) -> str:
    try:
        contract = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise SystemExit(f"{path}: {error}") from error

    version = contract.get("contract_version") if isinstance(contract, dict) else None
    if not isinstance(version, str) or not version.strip():
        raise SystemExit(f"{path}: contract_version must be a nonempty string")
    return version


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("marker", type=Path)
    parser.add_argument("vm_contract", type=Path, nargs="+")
    args = parser.parse_args()

    expected = read_version(args.marker)
    for path in args.vm_contract:
        actual = read_version(path)
        if actual != expected:
            raise SystemExit(f"{path}: expected contract_version {expected!r}, got {actual!r}")
        print(f"{path}: contract_version {actual} matches")


if __name__ == "__main__":
    main()
