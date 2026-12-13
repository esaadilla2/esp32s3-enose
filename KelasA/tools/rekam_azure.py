"""Rekam semua pesan yang SAMPAI di Azure IoT Hub -> hasil/sesi_azure.jsonl (bukti M5).

Perlu:  pip install azure-eventhub
Variabel lingkungan EVENTHUB_CONN = "Event Hub-compatible endpoint" (rahasia).
Berhenti dengan Ctrl+C; ringkasan lalu dicetak.
"""
import datetime as dt
import json
import os
import sys
from pathlib import Path

from azure.eventhub import EventHubConsumerClient, TransportType

HASIL = Path(__file__).resolve().parent.parent / "hasil"


def main():
    conn = os.environ.get("EVENTHUB_CONN", "")
    if not conn.startswith("Endpoint=sb://") or "EntityPath=" not in conn:
        sys.exit("EVENTHUB_CONN salah: harus diawali Endpoint=sb:// dan berisi EntityPath=")
    HASIL.mkdir(exist_ok=True)
    berkas = HASIL / f"sesi_azure_{dt.datetime.now():%H%M%S}.jsonl"
    semua = []

    with open(berkas, "w", encoding="utf-8") as f:
        def terima(_partisi, event):
            if event is None:
                return
            meta = {k.decode(): v.decode() if isinstance(v, bytes) else v
                    for k, v in (event.system_properties or {}).items()}
            props = {k.decode(): v.decode() if isinstance(v, bytes) else v
                     for k, v in (event.properties or {}).items()}
            if meta.get("iothub-connection-device-id") != "ESP32-001":
                return
            try:
                isi = json.loads(event.body_as_str())
            except ValueError:
                isi = {"mentah": event.body_as_str()}
            baris = {"diterima_utc": event.enqueued_time.isoformat(),
                     "properti": props, "isi": isi}
            semua.append(baris)
            f.write(json.dumps(baris) + "\n")
            f.flush()
            print(f"{len(semua):4d} {event.enqueued_time:%H:%M:%S} "
                  f"{props.get('category')}/{props.get('sub')} "
                  f"ts_sync={isi.get('ts_sync')} {isi.get('status') or isi.get('label') or ''} "
                  f"{isi.get('alasan') or ''}")

        klien = EventHubConsumerClient.from_connection_string(
            conn, consumer_group="$Default",
            transport_type=TransportType.AmqpOverWebsocket)
        print("Merekam... (Ctrl+C untuk berhenti)")
        try:
            with klien:
                klien.receive(on_event=terima, starting_position="@latest")
        except KeyboardInterrupt:
            pass

    print(f"\nTersimpan: {berkas} ({len(semua)} pesan)")
    if semua:
        waktu = [dt.datetime.fromisoformat(x["diterima_utc"]) for x in semua]
        inf = [dt.datetime.fromisoformat(x["diterima_utc"]) for x in semua
               if x["properti"].get("sub") == "inference"]
        print(f"Rentang: {(max(waktu) - min(waktu)).total_seconds() / 60:.1f} menit")
        if len(inf) > 1:
            jeda = [(b - a).total_seconds() for a, b in zip(sorted(inf), sorted(inf)[1:])]
            print(f"Jeda inference: min {min(jeda):.2f} s, maks {max(jeda):.2f} s")
        print("ID unik:", len({x['isi'].get('msg_id') for x in semua}), "dari", len(semua))


if __name__ == "__main__":
    main()
