import csv, gzip, hashlib, zipfile
from pathlib import Path

raw = Path("data/raw")
out = raw / "D1"
z = next(raw.glob("*.zip"))
zipfile.ZipFile(z).extractall(out)

files = [z] + sorted(p for p in out.rglob("*") if p.is_file())
with open("data/checksums.sha256", "w") as f:
    for p in files:
        f.write(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.as_posix()}\n")

for p in files:
    print("\nFILE:", p.name, p.stat().st_size, "byte")
    if not p.name.endswith((".csv", ".csv.gz")):
        continue
    opener = gzip.open if p.suffix == ".gz" else open
    with opener(p, "rt", newline="") as f:
        d = max(",;\t", key=f.readline().count)
        f.seek(0)
        r = csv.reader(f, delimiter=d)
        head = next(r)
        n = sum(1 for _ in r)
    print("baris data:", n, "| kolom:", len(head))
    print("8 kolom pertama:", head[:8])