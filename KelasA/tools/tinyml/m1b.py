import csv
import gzip
import math
from collections import Counter
from pathlib import Path

DATA_DIR = Path("data/raw/D1")
KOSONG = {"", "NA", "NaN", "nan", "NULL", "null"}


def check_float(val_str: str):
    v = float(val_str)
    if not math.isfinite(v):
        raise ValueError(f"Non-finite value: {val_str}")
    return v


def main():
    with open(DATA_DIR / "features.csv", newline="", encoding="utf-8") as f:
        d = max(",;\t", key=f.readline().count)
        f.seek(0)
        reader = csv.DictReader(f, delimiter=d)
        fieldnames = reader.fieldnames or []
        rows = list(reader)

    for k in ["batch", "gas", "lab", "col", "ace_conc", "eth_conc"]:
        print(k, dict(Counter(r[k] for r in rows)))

    print("kosong features:", sum(v in KOSONG for r in rows for v in r.values()))

    meta_cols = {"exp", "batch", "ace_conc", "eth_conc", "gas", "lab", "col"}
    feature_cols = [c for c in fieldnames if c not in meta_cols]

    f_min = math.inf
    f_max = -math.inf
    f_nonfinite = 0
    for r in rows:
        for c in feature_cols:
            try:
                v = check_float(r[c])
                if v < f_min:
                    f_min = v
                if v > f_max:
                    f_max = v
            except ValueError:
                f_nonfinite += 1

    print(
        f"features numeric: cols={len(feature_cols)}, rows={len(rows)}, "
        f"min={f_min:.6g}, max={f_max:.6g}, nonfinite={f_nonfinite}"
    )

    with gzip.open(DATA_DIR / "rawdata.csv.gz", "rt", newline="", encoding="utf-8") as f:
        d = max(",;\t", key=f.readline().count)
        f.seek(0)
        r = csv.reader(f, delimiter=d)
        head = next(r)
        print("10 kolom pertama raw:", head[:10])

        # Kolom 0..8 adalah metadata rawdata, kolom 9..7508 adalah dR_t1..dR_t7500
        ts_start_idx = 9
        r_min = math.inf
        r_max = -math.inf
        r_kosong = 0
        r_nonfinite = 0
        r_rows = 0
        for row in r:
            r_rows += 1
            for val in row[:ts_start_idx]:
                if val in KOSONG:
                    r_kosong += 1
            for val in row[ts_start_idx:]:
                if val in KOSONG:
                    r_kosong += 1
                    continue
                try:
                    v = check_float(val)
                    if v < r_min:
                        r_min = v
                    if v > r_max:
                        r_max = v
                except ValueError:
                    r_nonfinite += 1

    print("kosong raw:", r_kosong)
    print(
        f"rawdata numeric: ts_cols={len(head) - ts_start_idx}, rows={r_rows}, "
        f"min={r_min:.6g}, max={r_max:.6g}, nonfinite={r_nonfinite}"
    )


if __name__ == "__main__":
    main()
