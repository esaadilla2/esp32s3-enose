"""Picu satu alarm uji di papan lewat direct method (bukti event/alarm).
Pakai:  python tools/uji_alarm.py        (butuh IOT_SERVICE_CONN, papan harus sudah 'MQTT OK')
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from uji_ota import Hub

conn = os.environ.get("IOT_SERVICE_CONN", "")
if not conn:
    sys.exit("IOT_SERVICE_CONN kosong.")
status, isi = Hub(conn).panggil("uji_alarm", {})
print("Jawaban papan:", status, isi, "-> cek monitor: ALARM sensor_gagal (info)")