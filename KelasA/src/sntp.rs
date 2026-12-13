//! Ambil jam dari internet (SNTP) lewat UDP port 123.

use embassy_net::dns::DnsQueryType;
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_net::{IpEndpoint, Stack};
use embassy_time::{with_timeout, Duration};

/// Selisih detik antara epoch NTP (1900) dan epoch Unix (1970).
const NTP_KE_UNIX: u64 = 2_208_988_800;

/// Mengembalikan waktu Unix (detik, UTC), atau `None` kalau gagal.
pub async fn waktu_unix(stack: Stack<'_>) -> Option<u64> {
    let alamat = with_timeout(
        Duration::from_secs(5),
        stack.dns_query("pool.ntp.org", DnsQueryType::A),
    )
    .await
    .ok()?
    .ok()?;
    let server = IpEndpoint::new(*alamat.first()?, 123);

    let mut rx_meta = [PacketMetadata::EMPTY; 1];
    let mut tx_meta = [PacketMetadata::EMPTY; 1];
    let mut rx_buf = [0u8; 128];
    let mut tx_buf = [0u8; 128];
    let mut socket = UdpSocket::new(stack, &mut rx_meta, &mut rx_buf, &mut tx_meta, &mut tx_buf);
    socket.bind(0).ok()?;

    let mut minta = [0u8; 48];
    minta[0] = 0x23; // versi 4, mode klien
    socket.send_to(&minta, server).await.ok()?;

    let mut balasan = [0u8; 48];
    let (panjang, asal) = with_timeout(Duration::from_secs(5), socket.recv_from(&mut balasan))
        .await
        .ok()?
        .ok()?;

    // Harus dari server yang ditanya, mode server (4), dan bukan "kiss-of-death".
    if panjang < 48 || asal.endpoint != server || balasan[0] & 0x07 != 4 || balasan[1] == 0 {
        return None;
    }
    let detik = u32::from_be_bytes([balasan[40], balasan[41], balasan[42], balasan[43]]) as u64;
    detik.checked_sub(NTP_KE_UNIX)
}
