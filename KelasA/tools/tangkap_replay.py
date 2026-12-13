"""Rekam log replay dari papan -> hasil/replay.log dan hasil/replay_hasil.csv.

Pakai:  .venv\\Scripts\\python.exe tools\\tangkap_replay.py [COM10]
"""
import sys
import time
from pathlib import Path

import serial  # pip install pyserial

PORT = sys.argv[1] if len(sys.argv) > 1 else "COM10"
HASIL = Path(__file__).resolve().parent.parent / "hasil"


def buka():
    s = serial.Serial()
    s.port, s.baudrate, s.timeout = PORT, 115200, 1
    s.dtr = s.rts = False  # jangan me-reset papan saat port dibuka
    s.open()
    return s


def main():
    HASIL.mkdir(exist_ok=True)
    csv, port, selesai = [], None, False
    terakhir = time.time()
    log = open(HASIL / "replay.log", "w", encoding="utf-8")
    print(f"Menunggu {PORT}. Tekan tombol RST di papan. (Ctrl+C untuk batal)")
    try:
        while not selesai:
            try:
                if port is None:
                    port = buka()
                baris = port.readline().decode("utf-8", errors="replace").rstrip()
            except (serial.SerialException, OSError):
                port = None  # port hilang sebentar saat papan di-reset
                time.sleep(0.5)
                continue
            if not baris:
                if time.time() - terakhir > 30:
                    print("!! 30 detik tanpa data, port dibuka ulang...")
                    port.close()
                    port, terakhir = None, time.time()
                continue
            terakhir = time.time()
            print(baris)
            if "*** REPLAY AZURE ***" in baris:
                csv = []  # papan di-reset: mulai dari awal
                log.seek(0)
                log.truncate()
            log.write(f"{time.strftime('%H:%M:%S')} {baris}\n")
            log.flush()
            if baris.startswith("CSV,"):
                csv.append(baris[4:])
            selesai = baris.startswith("=== SELESAI") or baris.startswith("=== GAGAL")
    except KeyboardInterrupt:
        print("Dibatalkan.")
    log.close()
    if len(csv) > 1:
        nama = "replay_hasil.csv" if len(csv) - 1 == 58 else "replay_sebagian.csv"
        (HASIL / nama).write_text("\n".join(csv) + "\n", encoding="utf-8")
        print(f"Tersimpan: {HASIL / nama} ({len(csv) - 1} cuplikan)")
    print(f"Log: {HASIL / 'replay.log'}")


if __name__ == "__main__":
    main()