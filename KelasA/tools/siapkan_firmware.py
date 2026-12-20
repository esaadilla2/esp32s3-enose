"""Buat image OTA dari firmware GABUNGAN (src/bin/firmware.rs).

Pakai:  python tools/siapkan_firmware.py D:/iot/KelasA
Hasil:  fw/v1.bin, fw/v2.bin, fw/v2_selftest.bin, fw/v2_boot.bin (menimpa image lama dari ota_azure)
"""
import os, subprocess, sys
from pathlib import Path

if len(sys.argv) != 2 or not (Path(sys.argv[1]) / "Cargo.toml").exists():
    sys.exit("Pakai: python tools/siapkan_firmware.py <folder proyek berisi Cargo.toml>")
proyek = Path(sys.argv[1]).resolve()
sumber = proyek / "src" / "bin" / "firmware.rs"
if not sumber.exists() or "uji_alarm" not in sumber.read_text(encoding="utf-8", errors="ignore"):
    sys.exit("src/bin/firmware.rs belum versi tahap 2 (harus berisi 'uji_alarm'). Salin dulu berkas yang benar.")


def jalan(perintah, **env):
    print(">", " ".join(perintah))
    if subprocess.run(perintah, cwd=proyek, env={**os.environ, **env}).returncode:
        sys.exit("BERHENTI: perintah di atas gagal. Kirim teks errornya ke chat.")


(proyek / "fw").mkdir(exist_ok=True)
bangun = ["cargo", "+esp", "build", "--release", "--bin", "firmware"]
elf = "target/xtensa-esp32s3-none-elf/release/firmware"
for nama, kode, gagal in [("v2", "2", ""), ("v2_selftest", "2", "selftest"),
                          ("v2_boot", "2", "boot"), ("v1", "1", "")]:
    jalan(bangun, FW_CODE=kode, FW_FAIL=gagal)
    jalan(["espflash", "save-image", "--chip", "esp32s3", elf, f"fw/{nama}.bin"])
    print(f"fw/{nama}.bin: {(proyek / 'fw' / (nama + '.bin')).stat().st_size} byte")
print("\nSIAP. Lanjut: flash versi 1 (firmware gabungan) lewat kabel, lalu uji_ota.py 1.")"