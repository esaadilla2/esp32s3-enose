"""Penerbit tiruan 5A. Semua data SINTETIS.
Cetak saja : python penerbit_tiruan.py
Kirim Azure: set IOTHUB_DEVICE_CONNECTION_STRING, lalu python penerbit_tiruan.py --kirim
"""
import json, os, random, sys, time
from datetime import datetime, timezone

DEVICE_ID, TENANT = "ESP32-001", "g01"
LABEL = ["air", "eth-0.1", "eth-0.3", "eth-1", "ace-0.1", "ace-0.3", "ace-1",
         "ace-0.1-eth-0.1", "ace-0.1-eth-0.3", "ace-0.1-eth-1",
         "ace-0.3-eth-0.1", "ace-1-eth-0.1"]  # CEK urutannya dengan d1_model.rs
RUN, MULAI, nomor = int(time.time()), time.monotonic(), 0


def dasar():
    global nomor
    nomor += 1
    return {"schema_version": "1.0", "device_id": DEVICE_ID,
            "msg_id": f"{DEVICE_ID}-{RUN}-{nomor:06d}",
            "ts": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "ts_sync": True, "uptime_ms": int((time.monotonic() - MULAI) * 1000),
            "fw_version": "0.0.0", "mode": "replay", "synthetic": True}


def pesan():
    skor = [random.random() for _ in LABEL]
    skor = [round(s / sum(skor), 4) for s in skor]
    i = skor.index(max(skor))
    yield "state", "online", {**dasar(), "status": "online", "alasan": "boot", "slot_aktif": "A"}
    yield "telemetry", "inference", {**dasar(), "model_id": "P1-v1", "model_sha256": "sintetis",
        "tugas": "klasifikasi", "label": LABEL[i], "label_idx": i, "skor": skor,
        "nilai": None, "nilai_satuan": None, "latensi_inferensi_us": random.randint(50, 500),
        "sumber_cuplikan": "sintetis"}
    yield "telemetry", "raw", {**dasar(), "kanal": [f"s{n:02d}" for n in range(16)],
        "nilai_adc": [random.randint(0, 32767) for _ in range(16)], "nilai_satuan": "LSB",
        "resistansi_kohm": [round(random.uniform(1, 100), 2) for _ in range(16)],
        "suhu_c": None, "kelembapan_rh": None}
    yield "telemetry", "health", {**dasar(), "heap_bebas_byte": 100000, "rssi_dbm": -50,
        "reconnect_count": 0, "publish_gagal_count": 0, "reset_reason": "power_on",
        "slot_aktif": "A"}
    yield "event", "alarm", {**dasar(), "jenis": "sensor_gagal", "tingkat": "info",
        "nilai_pemicu": 0, "ambang": 0, "pesan": "alarm uji sintetis"}


def main():
    client = None
    if "--kirim" in sys.argv:
        # pyrefly: ignore[missing-import]
        from azure.iot.device import IoTHubDeviceClient, Message
        client = IoTHubDeviceClient.create_from_connection_string(
            os.environ["IOTHUB_DEVICE_CONNECTION_STRING"])
        client.connect()
    for kategori, sub, isi in pesan():
        teks = json.dumps(isi)
        print(f"[{kategori}/{sub}] {teks}")
        if client:
            m = Message(teks, content_encoding="utf-8", content_type="application/json")
            m.custom_properties.update(category=kategori, sub=sub, tenant=TENANT)
            client.send_message(m)
            time.sleep(1)
    if client:
        client.shutdown()


if __name__ == "__main__":
    main()