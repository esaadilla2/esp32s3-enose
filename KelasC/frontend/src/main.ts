
import './style.css'

const API_BASE_URL = (
  import.meta.env.VITE_API_BASE_URL || 'http://127.0.0.1:3000'
).replace(/\/+$/, '')

interface Report {
  id: number
  device_id: string
  timestamp: string
  classification: string
  confidence: number
}

interface Stats {
  active_devices: number
  total_records: number
  average_confidence: number
}

/* =========================
   FORMAT WAKTU
========================= */

function formatTimestamp(value: string): string {
  if (!value) return '-'

  const date = new Date(value)

  if (Number.isNaN(date.getTime())) {
    return value
  }

  return new Intl.DateTimeFormat('id-ID', {
    dateStyle: 'short',
    timeStyle: 'medium',
    timeZone: 'Asia/Jakarta',
  }).format(date)
}

/* =========================
   REPORTS AND STATISTICS API
========================= */

async function getReports(): Promise<Report[]> {
  const response = await fetch(`${API_BASE_URL}/reports`)

  if (!response.ok) {
    throw new Error(
      `Gagal mengambil data report: HTTP ${response.status}`,
    )
  }

  return await response.json()
}

async function getStats(): Promise<Stats> {
  const response = await fetch(`${API_BASE_URL}/stats`)

  if (!response.ok) {
    throw new Error(
      `Gagal mengambil statistik: HTTP ${response.status}`,
    )
  }

  return await response.json()
}

/* =========================
   DASHBOARD HTML
========================= */

document.querySelector<HTMLDivElement>('#app')!.innerHTML = `
  <div class="app-shell">

    <aside class="sidebar">
      <div class="brand">
        <div class="brand-mark">IOT</div>
        <div>
          <strong>SMT 5</strong>
          <span>Monitoring System</span>
        </div>
      </div>

      <nav class="navigation">
        <a class="nav-item active" href="#dashboard">
          <span>⌂</span>
          Dashboard
        </a>

        <a class="nav-item" href="#reports">
          <span>◉</span>
          Monitoring & Reports
        </a>

        <a class="nav-item" href="#latex-report">
          <span>&#9636;</span>
          Laporan
        </a>

        <a class="nav-item" href="#firmware-ota">
          <span>↥</span>
          Firmware OTA
        </a>
      </nav>
    </aside>

    <main class="main-content" id="dashboard">

      <header class="topbar">
        <div>
          <span class="page-label">CONTROL CENTER</span>
          <h1>ESP32-S3 Dashboard</h1>
          <p>Machine learning monitoring and firmware management</p>
        </div>
      </header>

      <section class="hero-section">
        <div class="classification-panel">
          <div class="panel-header">
            <div>
              <span class="eyebrow">LATEST CLASSIFICATION</span>
              <h2>Current Result</h2>
            </div>

            <span class="result-tag" id="latest-tag">-</span>
          </div>

          <div class="classification-main">
             <div class="classification-value" id="latest-classification">
              --
            </div>

            <div class="confidence">
              <span>MODEL CONFIDENCE</span>
              <strong id="latest-confidence">0%</strong>
            </div>
          </div>

          <div class="result-meta">
            <div>
              <span>DEVICE</span>
              <strong id="latest-device">-</strong>
            </div>

            <div>
              <span>LAST UPDATE</span>
              <strong id="latest-update">-</strong>
            </div>
          </div>
        </div>

        <div class="stats-column">
          <div class="stat-panel">
            <span>ACTIVE DEVICE</span>
            <strong id="active-devices">0</strong>
            <small>ESP32-S3 devices</small>
          </div>

          <div class="stat-panel">
            <span>TOTAL RECORDS</span>
            <strong id="total-records">0</strong>
            <small>Stored classifications</small>
          </div>

          <div class="stat-panel">
            <span>AVG. CONFIDENCE</span>
            <strong id="average-confidence">0%</strong>
            <small>Latest records</small>
          </div>
        </div>
      </section>

      <section class="health-section" id="devices">
        <div class="panel-header">
          <div>
            <span class="eyebrow">DEVICE REGISTRY</span>
            <h2>Daftar Perangkat</h2>
          </div>

          <span class="sensor-data-status" id="devices-status">
            Memuat...
          </span>
        </div>

        <div class="table-container">
          <table>
            <thead>
              <tr>
                <th>PERANGKAT</th>
                <th>KEADAAN</th>
                <th>ALASAN TERAKHIR</th>
                <th>KETERSEDIAAN</th>
                <th>EPISODE LURING</th>
              </tr>
            </thead>

            <tbody id="devices-body"></tbody>
          </table>
        </div>
      </section>

      <section class="health-section" id="ingestion-health">
        <div class="panel-header">
          <div>
            <span class="eyebrow">INGESTION HEALTH</span>
            <h2>Kesehatan Penerimaan</h2>
          </div>

          <span class="sensor-data-status" id="health-status">
            Memuat...
          </span>
        </div>

        <div class="health-grid">
          <div class="stat-panel">
            <span>PESAN DITERIMA</span>
            <strong id="health-accepted">--</strong>
            <small id="health-accepted-detail">Menunggu data</small>
          </div>

          <div class="stat-panel">
            <span>LAJU PENOLAKAN</span>
            <strong id="health-reject-rate">--</strong>
            <small id="health-rejected">Menunggu data</small>
          </div>

          <div class="stat-panel">
            <span>LAJU DUPLIKAT</span>
            <strong id="health-dup-rate">--</strong>
            <small id="health-dup">Menunggu data</small>
          </div>
        </div>

        <p class="health-note" id="health-note"></p>

        <div class="table-container">
          <table>
            <thead>
              <tr>
                <th>ALASAN PENOLAKAN</th>
                <th>JUMLAH</th>
              </tr>
            </thead>

            <tbody id="health-reasons-body"></tbody>
          </table>
        </div>
      </section>

      <section class="content-panel" id="reports">
        <div class="panel-header history-header">
          <div>
            <span class="eyebrow">MONITORING DATA</span>
            <h2>Classification History</h2>
          </div>

          <div class="history-actions">
            <select id="device-filter">
              <option value="">All Devices</option>
            </select>

            <select id="range-filter">
              <option value="3600000">1 jam terakhir</option>
              <option value="86400000">24 jam terakhir</option>
              <option value="604800000">7 hari terakhir</option>
              <option value="0" selected>Semua waktu</option>
            </select>
          </div>
        </div>

        <div id="inference-chart" class="inference-chart-wrap"></div>

        <div class="table-container">
          <table>
            <thead>
              <tr>
                <th>TIME</th>
                <th>DEVICE</th>
                <th>RESULT</th>
                <th>CONFIDENCE</th>
              </tr>
            </thead>

            <tbody id="report-table-body"></tbody>
          </table>
        </div>
      </section>

      <section class="health-section" id="ota-progress">
        <div class="panel-header">
          <div>
            <span class="eyebrow">OTA CAMPAIGN</span>
            <h2>Kemajuan Kampanye OTA</h2>
          </div>

          <span class="sensor-data-status" id="ota-progress-status">
            Memuat...
          </span>
        </div>

        <p class="health-note">
          Lama di keadaan dihitung dari waktu perangkat. Potongan adalah nilai
          tertinggi yang pernah dilaporkan, dan tanda - berarti perangkat tidak
          melaporkannya.
        </p>

        <div class="table-container">
          <table>
            <thead>
              <tr>
                <th>KAMPANYE</th>
                <th>PERANGKAT</th>
                <th>FIRMWARE SASARAN</th>
                <th>KEADAAN SEKARANG</th>
                <th>POTONGAN</th>
                <th>LAMA DI KEADAAN INI</th>
                <th>HASIL</th>
                <th>TOTAL DURASI</th>
              </tr>
            </thead>

            <tbody id="ota-progress-body"></tbody>
          </table>
        </div>
      </section>

      <section class="ota-panel latex-panel" id="latex-report">
        <div class="ota-heading">
          <div>
            <span class="eyebrow">LAPORAN OTOMATIS</span>
            <h2>Laporan LaTeX Terbaru</h2>
            <p>PDF laporan hasil pipeline yang terakhir diunggah dari laptop.</p>
          </div>

          <button type="button" id="latex-report-refresh" class="latex-button latex-button-ghost">
            MUAT ULANG
          </button>
        </div>

        <p id="latex-report-status" class="latex-status">Memuat info laporan...</p>

        <div id="latex-report-detail" hidden>
          <div class="latex-grid">
            <div class="latex-item">
              <span class="latex-label">LABEL</span>
              <strong id="latex-report-label" class="latex-value"></strong>
            </div>
            <div class="latex-item">
              <span class="latex-label">DIUNGGAH</span>
              <span id="latex-report-time" class="latex-value"></span>
            </div>
            <div class="latex-item">
              <span class="latex-label">UKURAN</span>
              <span id="latex-report-size" class="latex-value"></span>
            </div>
          </div>

          <div class="latex-item latex-item-wide">
            <span class="latex-label">SHA-256</span>
            <code id="latex-report-sha"></code>
          </div>

          <a id="latex-report-open" class="latex-button" href="#" target="_blank" rel="noopener">
            BUKA PDF LAPORAN
          </a>
        </div>
      </section>

      <section class="ota-panel" id="firmware-ota">
        <div class="ota-heading">
          <div>
            <span class="eyebrow">DEVICE MANAGEMENT</span>
            <h2>Firmware OTA</h2>
            <p>Upload firmware baru ke ESP32-S3.</p>
          </div>
        </div>

        <form id="ota-upload-form">
          <div class="firmware-details">
          <label for="ota-upload-token">
            UPLOAD AUTHENTICATION TOKEN
          </label>

          <input
          id="ota-upload-token"
          type="password"
          autocomplete="off"
          placeholder="Masukkan token upload"
          required
        />
            <label>
              DEVICE ID
              <input
                id="ota-device-id"
                name="device_id"
                type="text"
                value="ESP32-001"
                required
              />
            </label>

            <label>
              FIRMWARE VERSION
              <input
                id="ota-version"
                name="version"
                type="text"
                placeholder="3.0.2"
                required
              />
            </label>

            <label>
              FIRMWARE FILE (.bin)
              <input
                id="ota-firmware"
                name="firmware"
                type="file"
                accept=".bin"
                required
              />
            </label>

            <label>
              KODE VERSI (ANGKA, MISAL. 3)
              <input
                id="ota-version-code"
                name="fw_version_code"
                type="number"
                min="1"
                step="1"
                placeholder="3"
              />
            </label>

            <label class="ota-send-option">
              <input id="ota-send-device" type="checkbox" />
              KIRIM KE PERANGKAT SETELAH UPLOAD
            </label>

            <label>
              KONFIRMASI (KETIK KIRIM-KE-PAPAN)
              <input
                id="ota-confirm"
                type="text"
                autocomplete="off"
                placeholder="KIRIM-KE-PAPAN"
              />
            </label>
          </div>

          <p id="ota-upload-status" role="status"></p>
          <pre id="ota-upload-result"></pre>

          <p id="ota-run-status" role="status"></p>

          <button class="ota-button" type="submit">
            UPLOAD FIRMWARE
          </button>
        </form>
      </section>

      <footer>
        IoT SMT 5 · ESP32-S3 Monitoring System
      </footer>

    </main>
  </div>
`

/* =========================
   NAVIGATION
========================= */

const navItems =
  document.querySelectorAll<HTMLAnchorElement>(
    '.navigation .nav-item',
  )

navItems.forEach((item) => {
  item.addEventListener('click', () => {
    navItems.forEach((nav) =>
      nav.classList.remove('active'),
    )

    item.classList.add('active')
  })
})

/* =========================
   REPORT DISPLAY
========================= */

let allReports: Report[] = []

function updateDeviceFilter(reports: Report[]) {
  const select =
    document.querySelector<HTMLSelectElement>(
      '#device-filter',
    )

  if (!select) return

  const previousValue = select.value

  const deviceIds = [
    ...new Set(
      reports
        .map((report) => report.device_id)
        .filter(Boolean),
    ),
  ].sort()

  select.replaceChildren(
    new Option('All Devices', ''),
  )

  deviceIds.forEach((deviceId) => {
    select.add(new Option(deviceId, deviceId))
  })

  if (deviceIds.includes(previousValue)) {
    select.value = previousValue
  }
}

/* =========================
   RENTANG WAKTU DAN GRAFIK INFERENSI (D3)
========================= */

const MAX_TABLE_ROWS = 200
const SVG_NS = 'http://www.w3.org/2000/svg'

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

function selectedReports(): Report[] {
  const deviceId =
    document.querySelector<HTMLSelectElement>('#device-filter')?.value ?? ''

  return deviceId
    ? allReports.filter((report) => report.device_id === deviceId)
    : allReports
}

function svgEl(
  name: string,
  attrs: Record<string, string | number>,
  text?: string,
): SVGElement {
  const element = document.createElementNS(SVG_NS, name) as SVGElement

  for (const [key, value] of Object.entries(attrs)) {
    element.setAttribute(key, String(value))
  }

  if (text !== undefined) element.textContent = text

  return element
}

function formatAxisTime(t: number, span: number): string {
  return new Intl.DateTimeFormat(
    'id-ID',
    span < 86400000
      ? { hour: '2-digit', minute: '2-digit', timeZone: 'Asia/Jakarta' }
      : {
          day: '2-digit',
          month: '2-digit',
          hour: '2-digit',
          minute: '2-digit',
          timeZone: 'Asia/Jakarta',
        },
  ).format(new Date(t))
}

function renderInferenceChart(reports: Report[]) {
  const container = document.querySelector<HTMLElement>('#inference-chart')

  if (!container) return

  container.replaceChildren()

  const points = reports
    .map((report) => ({
      t: new Date(report.timestamp).getTime(),
      label: String(report.classification),
      confidence: report.confidence,
    }))
    .filter((point) => Number.isFinite(point.t))
    .sort((a, b) => a.t - b.t)

  if (points.length === 0) {
    const empty = document.createElement('p')

    empty.className = 'health-note'
    empty.textContent = 'Tidak ada hasil inferensi pada rentang waktu ini.'
    container.append(empty)

    return
  }

  const labels = [...new Set(points.map((point) => point.label))].sort()
  const width = 900
  const left = 130
  const right = 20
  const top = 16
  const bottom = 48
  const rowHeight = 22
  const height = top + bottom + labels.length * rowHeight
  const minT = points[0].t
  const maxT = points[points.length - 1].t
  const span = Math.max(maxT - minT, 1)

  const x = (t: number) =>
    left + ((t - minT) / span) * (width - left - right)

  const y = (label: string) =>
    top + labels.indexOf(label) * rowHeight + rowHeight / 2

  const svg = svgEl('svg', {
    viewBox: `0 0 ${width} ${height}`,
    role: 'img',
    'aria-label': 'Deret waktu hasil inferensi',
  })

  labels.forEach((label) => {
    svg.append(
      svgEl('line', {
        x1: left,
        x2: width - right,
        y1: y(label),
        y2: y(label),
        class: 'chart-grid-line',
      }),
      svgEl(
        'text',
        {
          x: left - 8,
          y: y(label) + 4,
          'text-anchor': 'end',
          class: 'chart-axis-label',
        },
        label,
      ),
    )
  })

  for (let i = 0; i <= 4; i++) {
    const t = minT + (span * i) / 4

    svg.append(
      svgEl(
        'text',
        {
          x: x(t),
          y: height - 22,
          'text-anchor': 'middle',
          class: 'chart-axis-label',
        },
        formatAxisTime(t, span),
      ),
    )
  }

  svg.append(
    svgEl(
      'text',
      {
        x: left + (width - left - right) / 2,
        y: height - 4,
        'text-anchor': 'middle',
        class: 'chart-axis-label',
      },
      'Waktu (WIB)',
    ),
    svgEl('text', { x: 4, y: top + 4, class: 'chart-axis-label' }, 'Kelas'),
  )

  points.forEach((point) => {
    const circle = svgEl('circle', {
      cx: x(point.t),
      cy: y(point.label),
      r: 3,
      class: 'inference-point',
    })

    circle.append(
      svgEl(
        'title',
        {},
        `${point.label} · ${(point.confidence * 100).toFixed(1)}% · ${formatTimestamp(new Date(point.t).toISOString())}`,
      ),
    )
    svg.append(circle)
  })

  const caption = document.createElement('p')

  caption.className = 'health-note'
  caption.textContent =
    `${points.length} hasil inferensi dalam rentang ini (waktu WIB). ` +
    `Tabel di bawah menampilkan maksimal ${MAX_TABLE_ROWS} yang terbaru.`

  container.append(svg, caption)
}

function displayReports(reports: Report[]) {
  const rangeMs = Number(
    document.querySelector<HTMLSelectElement>('#range-filter')?.value ?? '0',
  )

  const cutoff = rangeMs > 0 ? Date.now() - rangeMs : 0

  const inRange = reports.filter((report) => {
    const t = new Date(report.timestamp).getTime()

    return Number.isFinite(t) && t >= cutoff
  })

  renderInferenceChart(inRange)

  const newest = [...inRange].sort(
    (a, b) =>
      new Date(b.timestamp).getTime() - new Date(a.timestamp).getTime(),
  )

  renderReportRows(newest.slice(0, MAX_TABLE_ROWS))
}

document
  .querySelector<HTMLSelectElement>('#range-filter')
  ?.addEventListener('change', () => {
    displayReports(selectedReports())
  })

function renderReportRows(reports: Report[]) {
  const tableBody =
    document.querySelector<HTMLTableSectionElement>(
      '#report-table-body',
    )

  if (!tableBody) return

  tableBody.innerHTML = reports
    .map((report) => {
      const time = formatTimestamp(report.timestamp)

      const confidence =
        (report.confidence * 100).toFixed(1)

      const classification =
        report.classification.toUpperCase()

      const resultClass =
        classification === 'AMAN' ||
        classification === 'NORMAL'
          ? 'normal'
          : 'warning'

      return `
        <tr>
          <td>${time}</td>
          <td>${escapeHtml(report.device_id)}</td>

          <td>
            <span class="result ${resultClass}">
              ${escapeHtml(classification)}
            </span>
          </td>

          <td>${confidence}%</td>
        </tr>
      `
    })
    .join('')
}

function displayStats(stats: Stats) {
  const activeDevices =
    document.querySelector<HTMLElement>(
      '#active-devices',
    )

  const totalRecords =
    document.querySelector<HTMLElement>(
      '#total-records',
    )

  const averageConfidence =
    document.querySelector<HTMLElement>(
      '#average-confidence',
    )

  if (activeDevices) {
    activeDevices.textContent =
      stats.active_devices.toString()
  }

  if (totalRecords) {
    totalRecords.textContent =
      stats.total_records.toString()
  }

  if (averageConfidence) {
    averageConfidence.textContent =
      `${(stats.average_confidence * 100).toFixed(1)}%`
  }
}

function displayLatestReport(reports: Report[]) {
  if (reports.length === 0) return

  const latest = reports[0]

  const classification =
    latest.classification.toUpperCase()

  const confidence =
    (latest.confidence * 100).toFixed(1)

  const latestTag =
    document.querySelector<HTMLElement>(
      '#latest-tag',
    )

  const latestClassification =
    document.querySelector<HTMLElement>(
      '#latest-classification',
    )

  const latestConfidence =
    document.querySelector<HTMLElement>(
      '#latest-confidence',
    )

  const latestDevice =
    document.querySelector<HTMLElement>(
      '#latest-device',
    )

  const latestUpdate =
    document.querySelector<HTMLElement>(
      '#latest-update',
    )

  if (latestTag) {
    latestTag.textContent = classification
  }

  if (latestClassification) {
    latestClassification.textContent =
      classification
  }

  if (latestConfidence) {
    latestConfidence.textContent =
      `${confidence}%`
  }

  if (latestDevice) {
    latestDevice.textContent =
      latest.device_id
  }

  if (latestUpdate) {
    latestUpdate.textContent =
      formatTimestamp(latest.timestamp)
  }
}

/* =========================
   INGESTION HEALTH (D5)
========================= */

interface IngestionCounts {
  accepted_health: number
  accepted_inference: number
  accepted_ota: number
  duplicate: number
  rejected: number
}

interface IngestionHealth {
  document_counts: IngestionCounts
  without_received_at: IngestionCounts
  rejection_reasons: Record<string, number>
  rows: { hour_utc: string }[]
}

function isIngestionCounts(value: unknown): value is IngestionCounts {
  if (!value || typeof value !== 'object') return false

  const v = value as Record<string, unknown>

  return [
    'accepted_health',
    'accepted_inference',
    'accepted_ota',
    'duplicate',
    'rejected',
  ].every(
    (key) =>
      typeof v[key] === 'number' &&
      Number.isFinite(v[key] as number),
  )
}

async function getIngestionHealth(): Promise<IngestionHealth> {
  const response = await fetch(
    `${API_BASE_URL}/stats/ingestion-health`,
  )

  if (!response.ok) {
    throw new Error(
      `Gagal mengambil kesehatan penerimaan: HTTP ${response.status}`,
    )
  }

  const data = (await response.json()) as Partial<IngestionHealth> | null

  if (
    !data ||
    !isIngestionCounts(data.document_counts) ||
    !isIngestionCounts(data.without_received_at) ||
    !data.rejection_reasons ||
    typeof data.rejection_reasons !== 'object' ||
    !Array.isArray(data.rows)
  ) {
    throw new Error('Format kesehatan penerimaan dari API tidak valid')
  }

  return data as IngestionHealth
}

function ringkasAlasan(raw: string): string {
  const m = raw.match(
    /^kategori atau subtopik tidak dikenal: category=Some\("(\w+)"\), sub=Some\("(\w+)"\)$/,
  )

  return m ? `topik tidak dikenal: ${m[1]}/${m[2]}` : raw
}

function formatPercent(part: number, total: number): string {
  return total > 0 ? `${((part / total) * 100).toFixed(1)}%` : '--'
}

function setText(selector: string, text: string) {
  const element = document.querySelector<HTMLElement>(selector)

  if (element) element.textContent = text
}

async function refreshIngestionHealth() {
  const statusElement = document.querySelector<HTMLElement>(
    '#health-status',
  )

  if (!statusElement) return

  try {
    const health = await getIngestionHealth()
    const c = health.document_counts

    const accepted =
      c.accepted_health + c.accepted_inference + c.accepted_ota
    const total = accepted + c.rejected + c.duplicate

    setText('#health-accepted', accepted.toString())
    setText(
      '#health-accepted-detail',
      `inferensi ${c.accepted_inference} · health ${c.accepted_health} · OTA ${c.accepted_ota}`,
    )
    setText('#health-reject-rate', formatPercent(c.rejected, total))
    setText('#health-rejected', `${c.rejected} dari ${total} pesan`)
    setText('#health-dup-rate', formatPercent(c.duplicate, total))
    setText('#health-dup', `${c.duplicate} dari ${total} pesan`)

    const w = health.without_received_at
    const missing =
      w.accepted_health +
      w.accepted_inference +
      w.accepted_ota +
      w.duplicate

    const hours = new Set(health.rows.map((row) => row.hour_utc)).size

    if (missing > 0) {
      setText(
        '#health-note',
        `Laju per jam belum dapat dihitung: ${missing} dokumen belum memiliki waktu terima (received_at). Angka di atas adalah total keseluruhan.`,
      )
    } else if (hours > 0) {
      setText(
        '#health-note',
        `Laju pesan masuk rata-rata ${(total / hours).toFixed(1)} pesan per jam (jam UTC yang memiliki pesan).`,
      )
    } else {
      setText('#health-note', '')
    }

    const body = document.querySelector<HTMLTableSectionElement>(
      '#health-reasons-body',
    )

    if (body) {
      const entries = Object.entries(health.rejection_reasons)
        .filter(([, count]) => Number.isFinite(count))
        .sort((a, b) => b[1] - a[1])

      const rows = entries.map(([reason, count]) => {
        const tr = document.createElement('tr')
        const reasonCell = document.createElement('td')
        const countCell = document.createElement('td')

        reasonCell.textContent = ringkasAlasan(reason)
        countCell.textContent = String(count)
        tr.append(reasonCell, countCell)

        return tr
      })

      if (rows.length === 0) {
        const tr = document.createElement('tr')
        const cell = document.createElement('td')

        cell.colSpan = 2
        cell.textContent = 'Tidak ada penolakan'
        tr.append(cell)
        rows.push(tr)
      }

      body.replaceChildren(...rows)
    }

    statusElement.textContent =
      `Diperbarui ${formatTimestamp(new Date().toISOString())}`
  } catch (error) {
    statusElement.textContent =
      error instanceof Error
        ? error.message
        : 'Gagal memuat kesehatan penerimaan'

    console.error('Gagal refresh kesehatan penerimaan:', error)
  }
}

/* =========================
   DEVICE LIST (D1) DAN OTA PROGRESS (D4)
========================= */

interface DeviceAvailability {
  device_id: string
  current_state: string
  state_detail?: string
  current_reason?: string
  online_proportion: number | null
  offline_episodes: number
}

async function getDeviceAvailability(): Promise<DeviceAvailability[]> {
  const response = await fetch(
    `${API_BASE_URL}/stats/device-availability`,
  )

  if (!response.ok) {
    throw new Error(
      `Gagal mengambil daftar perangkat: HTTP ${response.status}`,
    )
  }

  const data = (await response.json()) as { devices?: unknown } | null

  if (!data || !Array.isArray(data.devices)) {
    throw new Error('Format daftar perangkat dari API tidak valid')
  }

  return data.devices.filter(
    (item): item is DeviceAvailability =>
      !!item &&
      typeof item === 'object' &&
      typeof (item as DeviceAvailability).device_id === 'string' &&
      typeof (item as DeviceAvailability).current_state === 'string',
  )
}

function deviceStateBadge(device: DeviceAvailability): {
  text: string
  css: string
} {
  const detail =
    device.state_detail ??
    (device.current_state === 'online' ? 'online' : 'tidak_diketahui')

  switch (detail) {
    case 'online':
      return { text: 'DARING', css: 'normal' }
    case 'offline_pemberitahuan':
      return { text: 'LURING · PEMBERITAHUAN', css: 'warning' }
    case 'offline_hilang_kontak':
      return { text: 'LURING · HILANG KONTAK', css: 'danger' }
    default:
      return { text: 'TIDAK DIKETAHUI', css: 'unknown' }
  }
}

function makeCell(text: string): HTMLTableCellElement {
  const cell = document.createElement('td')

  cell.textContent = text

  return cell
}

function makeBadgeCell(text: string, css: string): HTMLTableCellElement {
  const cell = document.createElement('td')
  const badge = document.createElement('span')

  badge.className = `result ${css}`
  badge.textContent = text
  cell.append(badge)

  return cell
}

function makeEmptyRow(columns: number, text: string): HTMLTableRowElement {
  const row = document.createElement('tr')
  const cell = document.createElement('td')

  cell.colSpan = columns
  cell.textContent = text
  row.append(cell)

  return row
}

function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return '-'

  const s = Math.floor(ms / 1000)

  if (s < 60) return `${s} dtk`

  const m = Math.floor(s / 60)

  if (m < 60) return `${m} mnt ${s % 60} dtk`

  const h = Math.floor(m / 60)

  if (h < 24) return `${h} jam ${m % 60} mnt`

  return `${Math.floor(h / 24)} hari ${h % 24} jam`
}

async function refreshDevices() {
  const statusElement = document.querySelector<HTMLElement>(
    '#devices-status',
  )

  const body = document.querySelector<HTMLTableSectionElement>(
    '#devices-body',
  )

  if (!statusElement || !body) return

  try {
    const devices = await getDeviceAvailability()

    const rows = devices.map((device) => {
      const badge = deviceStateBadge(device)
      const row = document.createElement('tr')

      row.append(
        makeCell(device.device_id),
        makeBadgeCell(badge.text, badge.css),
        makeCell(device.current_reason ? device.current_reason : '-'),
        makeCell(
          typeof device.online_proportion === 'number'
            ? `${(device.online_proportion * 100).toFixed(1)}%`
            : '-',
        ),
        makeCell(String(device.offline_episodes)),
      )

      return row
    })

    body.replaceChildren(
      ...(rows.length > 0
        ? rows
        : [
            makeEmptyRow(
              5,
              'Belum ada perangkat yang melaporkan state/online',
            ),
          ]),
    )

    statusElement.textContent =
      `Diperbarui ${formatTimestamp(new Date().toISOString())}`
  } catch (error) {
    statusElement.textContent =
      error instanceof Error
        ? error.message
        : 'Gagal memuat daftar perangkat'

    console.error('Gagal refresh daftar perangkat:', error)
  }
}

interface OtaDeviceStatus {
  device_id: string
  final_state: string
  final_timestamp: string
  outcome: string
  duration_s: number
  chunk_diterima: number | null
  chunk_total: number | null
}

interface OtaCampaignStatus {
  campaign_id: string
  fw_version_sasaran: string | null
  devices: OtaDeviceStatus[]
}

const OTA_OUTCOME: Record<string, { text: string; css: string }> = {
  success: { text: 'BERHASIL', css: 'normal' },
  failure: { text: 'GAGAL', css: 'danger' },
  rollback: { text: 'ROLLBACK', css: 'danger' },
  in_progress: { text: 'BERJALAN', css: 'warning' },
}

async function getOtaCampaigns(): Promise<OtaCampaignStatus[]> {
  const response = await fetch(`${API_BASE_URL}/stats/ota-campaigns`)

  if (!response.ok) {
    throw new Error(
      `Gagal mengambil kampanye OTA: HTTP ${response.status}`,
    )
  }

  const data = (await response.json()) as { campaigns?: unknown } | null

  if (!data || !Array.isArray(data.campaigns)) {
    throw new Error('Format kampanye OTA dari API tidak valid')
  }

  return data.campaigns.filter(
    (item): item is OtaCampaignStatus =>
      !!item &&
      typeof item === 'object' &&
      typeof (item as OtaCampaignStatus).campaign_id === 'string' &&
      Array.isArray((item as OtaCampaignStatus).devices),
  )
}

async function refreshOtaProgress() {
  const statusElement = document.querySelector<HTMLElement>(
    '#ota-progress-status',
  )

  const body = document.querySelector<HTMLTableSectionElement>(
    '#ota-progress-body',
  )

  if (!statusElement || !body) return

  try {
    const campaigns = await getOtaCampaigns()
    const rows: HTMLTableRowElement[] = []

    for (const campaign of [...campaigns].reverse()) {
      for (const device of campaign.devices) {
        const since = new Date(device.final_timestamp).getTime()

        const inState = Number.isFinite(since)
          ? formatDuration(Date.now() - since)
          : '-'

        const chunks =
          typeof device.chunk_total === 'number' &&
          device.chunk_total > 0 &&
          typeof device.chunk_diterima === 'number'
            ? `${device.chunk_diterima} / ${device.chunk_total}`
            : '-'

        const outcome = OTA_OUTCOME[device.outcome] ?? {
          text: 'TIDAK DIKETAHUI',
          css: 'unknown',
        }

        const row = document.createElement('tr')

        row.append(
          makeCell(campaign.campaign_id),
          makeCell(device.device_id),
          makeCell(campaign.fw_version_sasaran ?? '-'),
          makeCell(device.final_state),
          makeCell(chunks),
          makeCell(inState),
          makeBadgeCell(outcome.text, outcome.css),
          makeCell(
            Number.isFinite(device.duration_s)
              ? `${device.duration_s.toFixed(0)} dtk`
              : '-',
          ),
        )

        rows.push(row)
      }
    }

    body.replaceChildren(
      ...(rows.length > 0
        ? rows
        : [makeEmptyRow(8, 'Belum ada kampanye OTA')]),
    )

    statusElement.textContent =
      `Diperbarui ${formatTimestamp(new Date().toISOString())}`
  } catch (error) {
    statusElement.textContent =
      error instanceof Error
        ? error.message
        : 'Gagal memuat kemajuan OTA'

    console.error('Gagal refresh kemajuan OTA:', error)
  }
}

async function refreshDashboard() {
  try {
    const reports = await getReports()

    allReports = reports
    updateDeviceFilter(reports)

    const selectedDevice =
      document.querySelector<HTMLSelectElement>(
        '#device-filter',
      )?.value ?? ''

    displayReports(
      selectedDevice
        ? reports.filter(
            (report) =>
              report.device_id === selectedDevice,
          )
        : reports,
    )

    displayLatestReport(reports)

    const stats = await getStats()
    displayStats(stats)
  } catch (error) {
    console.error(
      'Gagal refresh dashboard:',
      error,
    )
  }
}

document
  .querySelector<HTMLSelectElement>('#device-filter')
  ?.addEventListener('change', (event) => {
    const select =
      event.currentTarget as HTMLSelectElement

    const deviceId = select.value

    const filteredReports = deviceId
      ? allReports.filter(
          (report) => report.device_id === deviceId,
        )
      : allReports

    displayReports(filteredReports)
  })



/* =========================
   FIRMWARE OTA UPLOAD
========================= */

const otaUploadForm =
  document.querySelector<HTMLFormElement>(
    '#ota-upload-form',
  )

const otaUploadStatus =
  document.querySelector<HTMLParagraphElement>(
    '#ota-upload-status',
  )

const otaUploadResult =
  document.querySelector<HTMLPreElement>(
    '#ota-upload-result',
  )

otaUploadForm?.addEventListener(
  'submit',
  async (event) => {
    event.preventDefault()

    const deviceInput =
      document.querySelector<HTMLInputElement>(
        '#ota-device-id',
      )

    const versionInput =
      document.querySelector<HTMLInputElement>(
        '#ota-version',
      )

    const firmwareInput =
      document.querySelector<HTMLInputElement>(
        '#ota-firmware',
      )

    const deviceId = deviceInput?.value.trim()
    const version = versionInput?.value.trim()
    const firmware = firmwareInput?.files?.[0]

    if (!deviceId || !version || !firmware) {
      if (otaUploadStatus) {
        otaUploadStatus.textContent =
          'Isi Device ID, version, dan pilih file firmware.'
      }

      return
    }

    const formData = new FormData()

    formData.append('device_id', deviceId)
    formData.append('version', version)
    formData.append('firmware', firmware)

    if (otaUploadStatus) {
      otaUploadStatus.textContent =
        'Sedang mengupload firmware...'
    }

    if (otaUploadResult) {
      otaUploadResult.textContent = ''
    }

    try {
      const uploadTokenInput =
        document.querySelector<HTMLInputElement>(
          '#ota-upload-token',
        )

      const uploadToken = uploadTokenInput?.value.trim()

      if (!uploadToken) {
        if (otaUploadStatus) {
          otaUploadStatus.textContent =
            'Masukkan token autentikasi upload terlebih dahulu.'
        }

        return
      }

      const sendToDevice =
        document.querySelector<HTMLInputElement>('#ota-send-device')?.checked ?? false
      const versionCode = Number(
        document.querySelector<HTMLInputElement>('#ota-version-code')?.value,
      )
      const confirmText =
        document.querySelector<HTMLInputElement>('#ota-confirm')?.value.trim() ?? ''

      if (sendToDevice) {
        if (!Number.isInteger(versionCode) || versionCode < 1) {
          if (otaUploadStatus) {
            otaUploadStatus.textContent =
              'Isi kode versi (angka bulat, minimal 1) untuk mengirim ke perangkat.'
          }

          return
        }

        if (confirmText !== 'KIRIM-KE-PAPAN') {
          if (otaUploadStatus) {
            otaUploadStatus.textContent =
              'Ketik KIRIM-KE-PAPAN pada kolom konfirmasi untuk mengirim ke perangkat.'
          }

          return
        }
      }

      showUploadProgress(0, 0, firmware.size)

      const result = await new Promise<string>((resolve, reject) => {
        const xhr = new XMLHttpRequest()
        xhr.open('POST', `${API_BASE_URL}/firmware/upload`)
        xhr.setRequestHeader('X-Upload-Token', uploadToken)
        xhr.upload.onprogress = (event) => {
          if (event.lengthComputable) {
            const percent = Math.round((event.loaded / event.total) * 100)
            showUploadProgress(percent, event.loaded, event.total)
          }
        }
        xhr.onload = () => {
          if (xhr.status >= 200 && xhr.status < 300) {
            resolve(xhr.responseText)
          } else {
            reject(new Error(xhr.responseText || `HTTP ${xhr.status}`))
          }
        }
        xhr.onerror = () => reject(new Error('Gagal terhubung ke backend.'))
        xhr.send(formData)
      })

      if (otaUploadStatus) {
        otaUploadStatus.textContent =
          'Firmware berhasil diupload!'
      }

      if (otaUploadResult) {
        try {
          otaUploadResult.textContent =
            JSON.stringify(
              JSON.parse(result),
              null,
              2,
            )
        } catch {
          otaUploadResult.textContent = result
        }
      }

      console.log('OTA upload berhasil:', result)

      if (sendToDevice) {
        await startOtaToDevice(uploadToken, version, versionCode)
      }
    } catch (error) {
      console.error('OTA upload gagal:', error)

      if (otaUploadStatus) {
        otaUploadStatus.textContent =
          `Upload gagal: ${
            error instanceof Error
              ? error.message
              : 'Kesalahan tidak diketahui'
          }`
      }
    }
  },
)

type OtaRunStatus = {
  campaign_id?: string
  total?: number
  sent?: number
  state?: string
  detail?: string
}

async function startOtaToDevice(
  token: string,
  version: string,
  versionCode: number,
): Promise<void> {
  const runStatus = document.querySelector<HTMLParagraphElement>('#ota-run-status')

  if (!runStatus) {
    return
  }

  runStatus.textContent = 'Memulai pengiriman OTA ke perangkat...'

  try {
    const response = await fetch(`${API_BASE_URL}/ota/start`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'X-Upload-Token': token,
      },
      body: JSON.stringify({
        version,
        fw_version_code: versionCode,
        kirim: true,
        konfirmasi: 'KIRIM-KE-PAPAN',
      }),
    })

    const text = await response.text()

    if (response.status !== 202) {
      runStatus.textContent = `Pengiriman OTA ditolak: HTTP ${response.status} ${text.slice(0, 200)}`
      return
    }

    pollOtaRun()
  } catch (error) {
    runStatus.textContent = `Gagal memulai pengiriman OTA: ${
      error instanceof Error ? error.message : 'kesalahan tidak diketahui'
    }`
  }
}

function pollOtaRun(): void {
  const runStatus = document.querySelector<HTMLParagraphElement>('#ota-run-status')

  if (!runStatus) {
    return
  }

  const timer = window.setInterval(async () => {
    try {
      const response = await fetch(`${API_BASE_URL}/ota/run-status`)

      if (!response.ok) {
        throw new Error(`HTTP ${response.status}`)
      }

      const status = (await response.json()) as OtaRunStatus
      const sent = status.sent ?? 0
      const total = status.total ?? 0
      const percent = total > 0 ? Math.round((sent / total) * 100) : 0
      const detail = status.detail ? ` - ${status.detail.slice(0, 200)}` : ''

      runStatus.textContent = `OTA ${status.campaign_id ?? ''}: ${
        status.state ?? 'tidak diketahui'
      } - potongan ${sent}/${total} (${percent}%)${detail}`

      if (status.state !== 'mengirim_offer' && status.state !== 'mengirim_chunk') {
        window.clearInterval(timer)
      }
    } catch (error) {
      runStatus.textContent = `Gagal membaca status OTA: ${
        error instanceof Error ? error.message : 'kesalahan tidak diketahui'
      }`
      window.clearInterval(timer)
    }
  }, 2000)
}

function formatUploadSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`
}

function showUploadProgress(
  percent: number,
  loaded: number,
  total: number,
): void {
  const status = document.querySelector<HTMLElement>('#ota-upload-status')
  if (!status) return

  let wrap = document.querySelector<HTMLElement>('#ota-upload-progress')
  if (!wrap) {
    wrap = document.createElement('div')
    wrap.id = 'ota-upload-progress'
    wrap.className = 'upload-progress'
    const bar = document.createElement('div')
    bar.id = 'ota-upload-progress-bar'
    bar.className = 'upload-progress-bar'
    wrap.appendChild(bar)
    status.insertAdjacentElement('beforebegin', wrap)
  }

  const barEl = document.querySelector<HTMLElement>('#ota-upload-progress-bar')
  if (barEl) barEl.style.width = `${percent}%`

  status.textContent =
    percent >= 100
      ? 'Terkirim 100%, menunggu respons server...'
      : `Mengupload firmware... ${percent}% (${formatUploadSize(loaded)} dari ${formatUploadSize(total)})`
}
/* =========================
   INITIAL LOAD AND AUTO REFRESH
========================= */

/* =========================
   LAPORAN LATEX TERBARU
========================= */

type LatexReportInfo = {
  label: string
  sha256: string
  size_bytes: number
  uploaded_at: string
}

async function refreshLatexReport(): Promise<void> {
  const status = document.querySelector<HTMLParagraphElement>('#latex-report-status')
  const detail = document.querySelector<HTMLDivElement>('#latex-report-detail')
  const link = document.querySelector<HTMLAnchorElement>('#latex-report-open')
  const label = document.querySelector<HTMLElement>('#latex-report-label')
  const time = document.querySelector<HTMLElement>('#latex-report-time')
  const size = document.querySelector<HTMLElement>('#latex-report-size')
  const sha = document.querySelector<HTMLElement>('#latex-report-sha')

  if (!status || !detail || !link || !label || !time || !size || !sha) {
    return
  }

  try {
    const response = await fetch(`${API_BASE_URL}/reports/latex`)

    if (response.status === 404) {
      status.textContent = 'Belum ada laporan LaTeX yang diunggah.'
      detail.hidden = true
      return
    }

    if (!response.ok) {
      throw new Error(`HTTP ${response.status}`)
    }

    const info = (await response.json()) as Partial<LatexReportInfo> | null

    if (
      !info ||
      typeof info.label !== 'string' ||
      typeof info.sha256 !== 'string' ||
      typeof info.size_bytes !== 'number' ||
      typeof info.uploaded_at !== 'string'
    ) {
      throw new Error('Format info laporan dari API tidak valid')
    }

    label.textContent = info.label
    time.textContent = new Date(info.uploaded_at).toLocaleString('id-ID')
    size.textContent = formatUploadSize(info.size_bytes)
    sha.textContent = info.sha256
    link.href = `${API_BASE_URL}/reports/latex/latest.pdf`
    detail.hidden = false
    status.textContent = 'Laporan terakhir tersedia.'
  } catch (error) {
    detail.hidden = true
    status.textContent = `Gagal memuat info laporan: ${
      error instanceof Error ? error.message : 'tidak diketahui'
    }`
  }
}

function initLatexReportPanel(): void {
  document
    .querySelector<HTMLButtonElement>('#latex-report-refresh')
    ?.addEventListener('click', () => {
      void refreshLatexReport()
    })

  void refreshLatexReport()
}
initLatexReportPanel()
void refreshDashboard()
void refreshIngestionHealth()

window.setInterval(() => {
  void refreshIngestionHealth()
}, 10000)

void refreshDevices()
void refreshOtaProgress()

window.setInterval(() => {
  void refreshDevices()
  void refreshOtaProgress()
}, 10000)

window.setInterval(() => {
  void refreshDashboard()
}, 5000)
