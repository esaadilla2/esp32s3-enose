"""Server OTA tiruan (peran 5C) untuk T-OTA-01..07 lewat Azure IoT Hub.

Pakai:  python tools\\uji_ota.py 1        (angka = nomor uji 1..7)
Variabel lingkungan (RAHASIA, jangan ditulis ke file):
  IOT_SERVICE_CONN  connection string kebijakan "service" IoT Hub
  EVENTHUB_CONN     Event Hub-compatible endpoint (sama seperti rekam_azure.py)
Hasil:  hasil/ota_status_T-OTA-0N.log
"""
import base64, csv, datetime as dt, hashlib, hmac, http.client, json, math, os, random, sys
import threading, time
from pathlib import Path
from urllib.parse import quote

AKAR = Path(__file__).resolve().parent.parent
PERANGKAT, POTONGAN = "ESP32-001", 2048
# nomor uji: (berkas firmware, versi di manifes)
UJI = {1: ("v2", 2), 2: ("v2", 2), 3: ("v2", 2), 4: ("v2_selftest", 2),
       5: ("v2_boot", 2), 6: ("v2", 0), 7: ("v2", 2)}


class Hub:
    def __init__(self, conn):
        bagian = dict(x.split("=", 1) for x in conn.strip().split(";") if x)
        if not {"HostName", "SharedAccessKeyName", "SharedAccessKey"} <= set(bagian):
            sys.exit("IOT_SERVICE_CONN salah: harus berisi HostName, SharedAccessKeyName, SharedAccessKey")
        self.host = bagian["HostName"]
        habis = int(time.time()) + 4 * 3600
        uri = quote(self.host, safe="")
        sig = base64.b64encode(hmac.new(base64.b64decode(bagian["SharedAccessKey"]),
                                        f"{uri}\n{habis}".encode(), hashlib.sha256).digest()).decode()
        self.token = (f"SharedAccessSignature sr={uri}&sig={quote(sig, safe='')}"
                      f"&se={habis}&skn={bagian['SharedAccessKeyName']}")
        self.koneksi = None

    def panggil(self, nama, muatan):
        """Panggil direct method. Mengembalikan (status perangkat, isi jawaban)."""
        badan = json.dumps({"methodName": nama, "responseTimeoutInSeconds": 30,
                            "payload": muatan}, separators=(",", ":"))
        for coba in range(1, 7):
            try:
                if self.koneksi is None:
                    self.koneksi = http.client.HTTPSConnection(self.host, timeout=45)
                self.koneksi.request("POST", f"/twins/{PERANGKAT}/methods?api-version=2021-04-12", badan,
                                     {"Authorization": self.token, "Content-Type": "application/json"})
                r = self.koneksi.getresponse()
                isi = r.read().decode(errors="replace")
            except (OSError, http.client.HTTPException) as e:
                self.koneksi = None
                print(f"  jaringan laptop: {e} (coba {coba})")
                time.sleep(3)
                continue
            if r.status == 200:
                j = json.loads(isi)
                return j.get("status"), j.get("payload")
            if r.status in (401, 403):
                sys.exit(f"Ditolak Azure ({r.status}). Cek connection string / kuota harian:\n{isi}")
            print(f"  Azure {r.status} (coba {coba}): {isi[:200]}")
            time.sleep(10 if r.status == 429 else 4)
        sys.exit("Gagal memanggil perangkat. Pastikan monitor serial menampilkan 'MQTT OK'.")


def rekam(conn, berkas, selesai, siap):
    """Simpan semua ota/status ke berkas; set `selesai` saat kampanye tuntas."""
    from azure.eventhub import EventHubConsumerClient, TransportType
    akhir = set()

    def terima(_p, ev):
        if ev is None:
            return
        meta = ev.system_properties or {}
        if meta.get(b"iothub-connection-device-id") != PERANGKAT.encode():
            return
        props = {k.decode(): v.decode() if isinstance(v, bytes) else v
                 for k, v in (ev.properties or {}).items()}
        if props.get("category") != "ota":
            return
        try:
            isi = json.loads(ev.body_as_str())
        except ValueError:
            return
        with open(berkas, "a", encoding="utf-8") as f:
            f.write(json.dumps({"diterima_utc": ev.enqueued_time.isoformat(), "isi": isi}) + "\n")
        print(f"  STATUS {isi.get('state_sebelumnya')} -> {isi.get('state')} {isi.get('alasan') or ''}"
              f"  (berjalan {isi.get('fw_version_berjalan')})")
        if isi.get("state") in ("FAILED", "CONFIRMED"):
            akhir.add(isi["state"])
        if isi.get("state") == "IDLE" and akhir:
            selesai.set()

    klien = EventHubConsumerClient.from_connection_string(
        conn, consumer_group="$Default", transport_type=TransportType.AmqpOverWebsocket)
    jumlah = len(klien.get_partition_ids())
    sudah = []

    def partisi_siap(_ctx):
        sudah.append(1)
        if len(sudah) >= jumlah:
            siap.set()

    threading.Thread(target=lambda: klien.receive(on_event=terima, on_partition_initialize=partisi_siap,
                                                  starting_position="@latest"), daemon=True).start()
    return klien


def manifes(data, kode, kampanye):
    return {"schema_version": "1.0", "campaign_id": kampanye, "device_id": PERANGKAT,
            "ts": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "fw_version": f"0.0.{kode}", "fw_version_code": kode,
            "fw_sha256": hashlib.sha256(data).hexdigest(), "fw_size_byte": len(data),
            "chunk_size_byte": POTONGAN, "chunk_count": math.ceil(len(data) / POTONGAN),
            "chunk_encoding": "base64", "min_fw_version_code": 0, "allow_downgrade": False,
            "timeout_unduh_s": 1800, "timeout_self_test_s": 120}


def potongan(data, seq, total, kampanye):
    d = data[seq * POTONGAN:(seq + 1) * POTONGAN]
    return {"schema_version": "1.0", "campaign_id": kampanye, "device_id": PERANGKAT,
            "seq": seq, "total": total, "data": base64.b64encode(d).decode(),
            "chunk_sha256": hashlib.sha256(d).hexdigest()}


def kampanye_ota(hub, nomor, data, kode):
    kampanye = f"ota-t{nomor:02d}-{dt.datetime.now():%H%M%S}"
    if nomor == 2:                       # image kecil supaya hemat kuota
        data = data[:8192]
    m = manifes(data, kode, kampanye)
    if nomor == 2:
        m["fw_sha256"] = "0" * 64
    if nomor == 3:
        m["timeout_unduh_s"] = 60
    status, isi = hub.panggil("ota_offer", m)
    print(f"Manifes {m['fw_version']} ({len(data)} byte, {m['chunk_count']} potongan) -> {status} {isi}")
    if status != 200:
        if status == 409:
            sys.exit("Papan masih mengerjakan kampanye lain. Tekan RST lalu ulangi.")
        return
    total = m["chunk_count"]
    urutan = list(range(total))
    if nomor == 3:
        urutan = urutan[:20]
    if nomor == 7:                       # ganda dan tidak berurutan
        for a in range(0, total - 1, 10):
            blok = urutan[a:a + 10]
            random.shuffle(blok)
            urutan[a:a + 10] = blok
        for i in range(len(urutan) - 1, 0, -25):
            urutan.insert(i, urutan[i - 1])
        print(f"T-07: {len(urutan) - total} potongan dikirim dua kali, urutan diacak")
    mulai, ditolak = time.time(), 0
    for i, seq in enumerate(urutan, 1):
        status, isi = hub.panggil("ota_chunk", potongan(data, seq, total, kampanye))
        if status != 200:
            ditolak += 1
            print(f"  potongan {seq} ditolak: {status} {isi}")
            if ditolak >= 5:
                sys.exit("Terlalu banyak penolakan, berhenti.")
            urutan.append(seq)
        if i % 25 == 0 or i == len(urutan):
            print(f"  terkirim {i}/{len(urutan)}  ({time.time() - mulai:.0f} s)")
    if nomor == 3:
        print("T-03: pengiriman sengaja dihentikan. Menunggu tenggat 60 detik...")


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in map(str, UJI):
        sys.exit("Pakai: python tools\\uji_ota.py <1..7>")
    nomor = int(sys.argv[1])
    nama, kode = UJI[nomor]
    berkas_fw = AKAR / "fw" / f"{nama}.bin"
    if not berkas_fw.exists():
        sys.exit(f"Tidak ada {berkas_fw}. Jalankan siapkan_ota.py dulu.")
    data = berkas_fw.read_bytes()
    layanan, eventhub = os.environ.get("IOT_SERVICE_CONN", ""), os.environ.get("EVENTHUB_CONN", "")
    if not eventhub.startswith("Endpoint=sb://"):
        sys.exit("EVENTHUB_CONN belum diisi.")
    hub = Hub(layanan)

    (AKAR / "hasil").mkdir(exist_ok=True)
    log = AKAR / "hasil" / f"ota_status_T-OTA-{nomor:02d}.log"
    log.write_text("", encoding="utf-8")
    selesai, siap = threading.Event(), threading.Event()
    eventhub = [b for b in eventhub.replace(";IOT_HUB_", "\n").splitlines() if b.strip()][0].strip()
    klien = rekam(eventhub, log, selesai, siap)
    print("Menyambung perekam ke Event Hub...")
    if not siap.wait(60):
        sys.exit("Perekam gagal tersambung dalam 60 detik. Cek EVENTHUB_CONN.")
    time.sleep(5)
    print("Perekam siap.")

    registri = AKAR / "hasil" / "registri_firmware.csv"
    baru = not registri.exists()
    with open(registri, "a", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        if baru:
            w.writerow(["waktu_utc", "uji", "fw_version", "berkas", "ukuran_byte", "sha256"])
        w.writerow([dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds"), f"T-OTA-{nomor:02d}",
                    f"0.0.{kode}", berkas_fw.name, len(data), hashlib.sha256(data).hexdigest()])

    kampanye_ota(hub, nomor, data, kode)
    print("Menunggu status akhir dari papan (maks 10 menit)...")
    tuntas, batas = False, time.time() + 600
    try:
        while time.time() < batas and not tuntas:
            tuntas = selesai.wait(1)   # pendek, supaya Ctrl+C bisa menyela di Windows
    except KeyboardInterrupt:
        print("\nDihentikan dengan Ctrl+C.")
    time.sleep(3)
    klien.close()
    print(f"\n{'SELESAI' if tuntas else 'WAKTU HABIS, status akhir tidak diterima'}. Log: {log}")


if __name__ == "__main__":
    main()