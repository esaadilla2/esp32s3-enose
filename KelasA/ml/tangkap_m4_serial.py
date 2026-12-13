"""Pemisah log serial M4 menjadi hasil/waktu_inferensi.csv dan hasil/uji_acuan_papan.csv."""

from __future__ import annotations

import argparse
from pathlib import Path


def parse_lines(lines: list[str]) -> tuple[list[str], list[str], list[str]]:
    waktu_rows: list[str] = []
    acuan_rows: list[str] = []
    ringkasan: list[str] = []

    mode: str | None = None
    for raw in lines:
        line = raw.strip()
        if line == "=== M4_WAKTU_CSV_START ===":
            mode = "waktu"
            continue
        if line == "=== M4_WAKTU_CSV_END ===":
            mode = None
            continue
        if line == "=== M4_UJI_ACUAN_CSV_START ===":
            mode = "acuan"
            continue
        if line == "=== M4_UJI_ACUAN_CSV_END ===":
            mode = None
            continue

        if mode == "waktu" and line:
            waktu_rows.append(line)
        elif mode == "acuan" and line:
            acuan_rows.append(line)
        elif line.startswith(("WAKTU_RINGKASAN:", "ACUAN_RINGKASAN:", "Model ")):
            ringkasan.append(line)

    return waktu_rows, acuan_rows, ringkasan


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--log", required=True, help="Path berkas log serial hasil m4_bench")
    args = parser.parse_args()

    lines = Path(args.log).read_text(encoding="utf-8", errors="replace").splitlines()
    waktu_rows, acuan_rows, ringkasan = parse_lines(lines)

    if not waktu_rows or not acuan_rows:
        raise SystemExit("Marker CSV M4 tidak ditemukan di log serial!")

    Path("hasil/waktu_inferensi.csv").write_text("\n".join(waktu_rows) + "\n", encoding="utf-8")
    Path("hasil/uji_acuan_papan.csv").write_text("\n".join(acuan_rows) + "\n", encoding="utf-8")
    print(f"Disimpan: hasil/waktu_inferensi.csv ({len(waktu_rows)-1} baris)")
    print(f"Disimpan: hasil/uji_acuan_papan.csv ({len(acuan_rows)-1} baris)")
    for r in ringkasan:
        print(r)


if __name__ == "__main__":
    main()

