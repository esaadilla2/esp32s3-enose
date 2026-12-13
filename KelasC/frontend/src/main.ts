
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

interface SensorReading {
  device_id: string
  timestamp: string
  temperature: number
  humidity: number
  gas_sensors: number[]
  type?: string
}

interface FirmwareStatus {
  device_id: string
  firmware_version: string
  reported_at?: string
  simulated?: boolean
}

/* =========================
   SENSOR API
========================= */

async function getLatestSensorReading(
  deviceId: string,
): Promise<SensorReading> {
  const response = await fetch(
    `${API_BASE_URL}/devices/${encodeURIComponent(deviceId)}/sensors/latest`,
  )

  if (!response.ok) {
    throw new Error(
      response.status === 404
        ? 'Belum ada data sensor untuk perangkat ini'
        : `Gagal mengambil data sensor: HTTP ${response.status}`,
    )
  }

  const reading: unknown = await response.json()

  if (
    !reading ||
    typeof reading !== 'object' ||
    !('gas_sensors' in reading) ||
    !('temperature' in reading) ||
    !('humidity' in reading) ||
    !('timestamp' in reading)
  ) {
    throw new Error('Format data sensor dari API tidak valid')
  }

  const sensor = reading as SensorReading

  if (
    !Array.isArray(sensor.gas_sensors) ||
    sensor.gas_sensors.length !== 8 ||
    !Number.isFinite(sensor.temperature) ||
    !Number.isFinite(sensor.humidity) ||
    !sensor.gas_sensors.every(Number.isFinite)
  ) {
    throw new Error('Format data sensor dari API tidak valid')
  }

  return sensor
}

async function getSensorHistory(
  deviceId: string,
): Promise<SensorReading[]> {
  const response = await fetch(
    `${API_BASE_URL}/devices/${encodeURIComponent(deviceId)}/sensors/history`,
  )

  if (!response.ok) {
    throw new Error(
      `Gagal mengambil riwayat sensor: HTTP ${response.status}`,
    )
  }

  const result: unknown = await response.json()

  if (!Array.isArray(result)) {
    throw new Error('Format riwayat sensor dari API tidak valid')
  }

  const readings: SensorReading[] = result

  for (const reading of readings) {
    if (
      !reading ||
      typeof reading.timestamp !== 'string' ||
      !Number.isFinite(new Date(reading.timestamp).getTime()) ||
      !Number.isFinite(reading.temperature) ||
      !Number.isFinite(reading.humidity)
    ) {
      throw new Error(
        'Ada data riwayat sensor dengan format tidak valid',
      )
    }
  }

  return readings
}

/* =========================
   SENSOR HISTORY CHART
========================= */

function renderSensorHistoryChart(readings: SensorReading[]) {
  const chartElement = document.querySelector<HTMLElement>(
    '#sensor-history-chart',
  )

  const placeholderElement = document.querySelector<HTMLElement>(
    '#sensor-chart-placeholder',
  )

  if (!chartElement || !placeholderElement) return

  if (readings.length === 0) {
    chartElement.innerHTML = ''
    placeholderElement.hidden = false
    placeholderElement.innerHTML = `
      <p>Belum ada riwayat pembacaan sensor.</p>
      <small>Grafik akan muncul setelah data sensor tersedia.</small>
    `
    return
  }

  const data = [...readings].sort(
    (a, b) =>
      new Date(a.timestamp).getTime() -
      new Date(b.timestamp).getTime(),
  )

  const width = 720
  const height = 280
  const padding = { top: 24, right: 24, bottom: 48, left: 52 }

  const plotWidth = width - padding.left - padding.right
  const plotHeight = height - padding.top - padding.bottom

  const values = data.flatMap((reading) => [
    reading.temperature,
    reading.humidity,
  ])

  const minValue = Math.floor(Math.min(...values) - 5)
  const maxValue = Math.ceil(Math.max(...values) + 5)
  const valueRange = Math.max(maxValue - minValue, 1)

  const x = (index: number) =>
    padding.left +
    (data.length === 1
      ? plotWidth / 2
      : (index / (data.length - 1)) * plotWidth)

  const y = (value: number) =>
    padding.top +
    ((maxValue - value) / valueRange) * plotHeight

  const temperaturePoints = data
    .map(
      (reading, index) =>
        `${x(index)},${y(reading.temperature)}`,
    )
    .join(' ')

  const humidityPoints = data
    .map(
      (reading, index) =>
        `${x(index)},${y(reading.humidity)}`,
    )
    .join(' ')

  const grid = Array.from({ length: 5 }, (_, index) => {
    const value = minValue + (valueRange * index) / 4
    const position = y(value)

    return `
      <line
        x1="${padding.left}"
        y1="${position}"
        x2="${width - padding.right}"
        y2="${position}"
        class="chart-grid-line"
      />
      <text
        x="${padding.left - 8}"
        y="${position + 4}"
        text-anchor="end"
        class="chart-axis-label"
      >${value.toFixed(0)}</text>
    `
  }).join('')

  const labels = data
    .map((reading, index) => {
      if (
        data.length > 6 &&
        index !== 0 &&
        index !== data.length - 1 &&
        index % Math.ceil(data.length / 5) !== 0
      ) {
        return ''
      }

      const label = new Date(
        reading.timestamp,
      ).toLocaleTimeString('id-ID', {
        hour: '2-digit',
        minute: '2-digit',
      })

      return `
        <text
          x="${x(index)}"
          y="${height - 16}"
          text-anchor="middle"
          class="chart-axis-label"
        >${label}</text>
      `
    })
    .join('')

  chartElement.innerHTML = `
    <div class="sensor-chart-legend">
      <span>
        <i class="legend-dot temperature-dot"></i>
        Suhu (°C)
      </span>
      <span>
        <i class="legend-dot humidity-dot"></i>
        Kelembapan (%)
      </span>
    </div>

    <div class="sensor-chart-svg-wrap">
      <svg
        viewBox="0 0 ${width} ${height}"
        role="img"
        aria-label="Grafik riwayat suhu dan kelembapan"
      >
        ${grid}

        <polyline
          points="${temperaturePoints}"
          class="sensor-line temperature-line"
        />

        <polyline
          points="${humidityPoints}"
          class="sensor-line humidity-line"
        />

        ${data
          .map(
            (reading, index) => `
              <circle
                cx="${x(index)}"
                cy="${y(reading.temperature)}"
                r="3.5"
                class="sensor-point temperature-point"
              >
                <title>Suhu ${reading.temperature} °C</title>
              </circle>

              <circle
                cx="${x(index)}"
                cy="${y(reading.humidity)}"
                r="3.5"
                class="sensor-point humidity-point"
              >
                <title>Kelembapan ${reading.humidity} %</title>
              </circle>
            `,
          )
          .join('')}

        ${labels}
      </svg>
    </div>

    <p class="sensor-chart-caption">
      ${data.length} pembacaan sensor ·
      ${new Date(
        data[data.length - 1].timestamp,
      ).toLocaleString('id-ID')}
    </p>
  `

  placeholderElement.hidden = true
}

async function refreshSensorHistoryChart() {
  const chartElement = document.querySelector<HTMLElement>(
    '#sensor-history-chart',
  )

  if (!chartElement) return

  try {
    const readings = await getSensorHistory('ESP32-001')
    renderSensorHistoryChart(readings)
  } catch (error) {
    console.error(
      'Gagal memuat grafik riwayat sensor:',
      error,
    )

    const placeholderElement =
      document.querySelector<HTMLElement>(
        '#sensor-chart-placeholder',
      )

    if (placeholderElement) {
      placeholderElement.hidden = true
    }

    chartElement.innerHTML = `
      <p class="sensor-chart-error">
        Gagal memuat grafik riwayat sensor.
        Periksa koneksi API dan format respons.
      </p>
    `
  }
}

/* =========================
   SENSOR MONITORING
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

async function refreshSensorMonitoring() {
  const statusElement = document.querySelector<HTMLElement>(
    '#sensor-data-status',
  )

  if (!statusElement) return

  try {
    statusElement.textContent = 'Memuat data sensor...'

    const reading =
      await getLatestSensorReading('ESP32-001')

    const temperatureElement =
      document.querySelector<HTMLElement>(
        '#sensor-temperature',
      )

    const humidityElement =
      document.querySelector<HTMLElement>(
        '#sensor-humidity',
      )

    if (temperatureElement) {
      temperatureElement.textContent =
        reading.temperature.toFixed(1)
    }

    if (humidityElement) {
      humidityElement.textContent =
        reading.humidity.toFixed(1)
    }

    reading.gas_sensors.forEach((value, index) => {
      const gasElement =
        document.querySelector<HTMLElement>(
          `#gas-sensor-${index + 1}`,
        )

      const unitElement =
        document.querySelector<HTMLElement>(
          `#gas-unit-${index + 1}`,
        )

      if (gasElement) {
        gasElement.textContent = value.toFixed(2)
      }

      if (unitElement) {
        unitElement.textContent = 'Nilai sensor'
      }
    })

    statusElement.textContent =
      `Data tersedia · ${formatTimestamp(reading.timestamp)}`
  } catch (error) {
    statusElement.textContent =
      error instanceof Error
        ? error.message
        : 'Gagal memuat data sensor'

    console.error('Gagal refresh sensor:', error)
  }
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
   DEVICE FIRMWARE API
========================= */

async function getDeviceFirmwareVersion(
  deviceId: string,
): Promise<FirmwareStatus> {
  const response = await fetch(
    `${API_BASE_URL}/devices/${encodeURIComponent(deviceId)}/firmware-version`,
  )

  if (!response.ok) {
    throw new Error(
      response.status === 404
        ? 'Belum ada versi firmware yang dilaporkan perangkat'
        : `Gagal mengambil versi firmware: HTTP ${response.status}`,
    )
  }

  return await response.json()
}

async function refreshFirmwareVersion() {
  const deviceInput =
    document.querySelector<HTMLInputElement>(
      '#ota-device-id',
    )

  const versionElement =
    document.querySelector<HTMLElement>(
      '#current-firmware-version',
    )

  const statusElement =
    document.querySelector<HTMLElement>(
      '#firmware-version-status',
    )

  if (!versionElement || !statusElement) return

  const deviceId =
    deviceInput?.value.trim() || 'ESP32-001'

  versionElement.textContent = 'Memuat...'
  statusElement.textContent =
    `Memeriksa perangkat ${deviceId}`

  try {
    const firmware =
      await getDeviceFirmwareVersion(deviceId)

    versionElement.textContent =
      `v${firmware.firmware_version}`

    statusElement.textContent = firmware.simulated
      ? 'Data simulasi — bukan versi aktual ESP32'
      : `Perangkat: ${firmware.device_id} · versi dilaporkan`
  } catch (error) {
    versionElement.textContent = 'Belum tersedia'

    statusElement.textContent =
      error instanceof Error
        ? error.message
        : 'Gagal mengambil versi firmware'
  }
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

            <span class="result-tag" id="latest-tag">Arabica Flores</span>
          </div>

          <div class="classification-main">
             <div class="classification-value" id="latest-classification">
              NORMAL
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

            <div>
              <span>STATUS</span>
              <strong class="blue-text">ONLINE</strong>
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

      <section class="sensor-section" id="sensor-monitoring">
        <div class="panel-header">
          <div>
            <span class="eyebrow">LIVE SENSOR DATA</span>
            <h2>Sensor Monitoring</h2>
            <p class="sensor-subtitle">
              Monitoring suhu, kelembapan, dan delapan kanal sensor gas.
            </p>
          </div>

          <span class="sensor-data-status" id="sensor-data-status">
            Menunggu data sensor
          </span>
        </div>

        <div class="sensor-environment-grid">
          <article class="sensor-card environment-card">
            <div class="sensor-card-heading">
              <span class="sensor-icon">°C</span>
              <span class="sensor-name">Temperature</span>
            </div>

            <div class="sensor-reading">
              <strong id="sensor-temperature">--</strong>
              <span>°C</span>
            </div>

            <small>DHT22 · Suhu lingkungan</small>
          </article>

          <article class="sensor-card environment-card">
            <div class="sensor-card-heading">
              <span class="sensor-icon">%</span>
              <span class="sensor-name">Humidity</span>
            </div>

            <div class="sensor-reading">
              <strong id="sensor-humidity">--</strong>
              <span>%</span>
            </div>

            <small>DHT22 · Kelembapan lingkungan</small>
          </article>
        </div>

        <div class="gas-section-heading">
          <h3>Gas Sensor Array</h3>
          <span>8 channels</span>
        </div>

        <div class="gas-sensor-grid">
          ${Array.from(
            { length: 8 },
            (_, index) => `
              <article class="sensor-card gas-card">
                <div class="sensor-card-heading">
                  <span class="gas-channel">CH ${index + 1}</span>
                  <span class="gas-indicator"></span>
                </div>

                <div class="sensor-reading">
                  <strong id="gas-sensor-${index + 1}">--</strong>
                </div>

                <small id="gas-unit-${index + 1}">
                  Menunggu data
                </small>
              </article>
            `,
          ).join('')}
        </div>

        <div class="sensor-chart-panel">
          <div class="panel-header">
            <div>
              <span class="eyebrow">SENSOR HISTORY</span>
              <h3>Sensor Trend</h3>
            </div>

            <span class="chart-placeholder-label">
              Grafik akan tersedia setelah data masuk
            </span>
          </div>

          <div
            class="sensor-chart-placeholder"
            id="sensor-chart-placeholder"
          >
            <p>Memuat riwayat sensor...</p>
          </div>

          <div
            id="sensor-history-chart"
            class="sensor-history-chart"
          ></div>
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

            <button
              class="report-button"
              id="generate-report-button"
              type="button"
            >
              Generate Report
            </button>
          </div>
        </div>

        <div class="table-container">
          <table>
            <thead>
              <tr>
                <th>TIME</th>
                <th>DEVICE</th>
                <th>RESULT</th>
                <th>CONFIDENCE</th>
                <th>STATUS</th>
              </tr>
            </thead>

            <tbody id="report-table-body"></tbody>
          </table>
        </div>
      </section>

      <section class="ota-panel" id="firmware-ota">
        <div class="ota-heading">
          <div>
            <span class="eyebrow">DEVICE MANAGEMENT</span>
            <h2>Firmware OTA</h2>
            <p>Upload firmware baru ke ESP32-S3.</p>
          </div>

          <div class="version-box">
            <span>CURRENT VERSION</span>
            <strong id="current-firmware-version">Memuat...</strong>
            <small id="firmware-version-status">
              Mengambil data perangkat...
            </small>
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
                placeholder="0.0.1-test"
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
          </div>

          <p id="ota-upload-status" role="status"></p>
          <pre id="ota-upload-result"></pre>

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

function displayReports(reports: Report[]) {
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
          <td>${report.device_id}</td>

          <td>
            <span class="result ${resultClass}">
              ${classification}
            </span>
          </td>

          <td>${confidence}%</td>

          <td>
            <span class="status-online">ONLINE</span>
          </td>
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
   FIRMWARE VERSION
========================= */

document
  .querySelector<HTMLInputElement>('#ota-device-id')
  ?.addEventListener('change', refreshFirmwareVersion)

/* =========================
   GENERATE PDF REPORT
========================= */

const generateReportButton =
  document.querySelector<HTMLButtonElement>(
    '#generate-report-button',
  )

generateReportButton?.addEventListener(
  'click',
  async () => {
    try {
      const response = await fetch(
        `${API_BASE_URL}/reports/pdf`,
      )

      if (!response.ok) {
        throw new Error(
          `Gagal membuat PDF report: HTTP ${response.status}`,
        )
      }

      const blob = await response.blob()

      if (blob.size === 0) {
        throw new Error('File PDF kosong')
      }

      const url = URL.createObjectURL(blob)
      const link = document.createElement('a')

      link.href = url
      link.download = 'classification_report.pdf'

      document.body.appendChild(link)
      link.click()
      link.remove()

      window.setTimeout(() => {
        URL.revokeObjectURL(url)
      }, 1000)

      console.log('PDF berhasil didownload')
    } catch (error) {
      console.error(
        'Gagal download PDF:',
        error,
      )

      alert(
        error instanceof Error
          ? `Gagal mengunduh PDF: ${error.message}`
          : 'Gagal mengunduh PDF',
      )
    }
  },
)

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

      const response = await fetch(
        `${API_BASE_URL}/firmware/upload`,
        {
          method: 'POST',
          headers: {
            'X-Upload-Token': uploadToken,
          },
          body: formData,
        },
      )

      const result = await response.text()

      if (!response.ok) {
        throw new Error(result)
      }

      if (otaUploadStatus) {
        otaUploadStatus.textContent =
          'Firmware berhasil diupload!'
      }

      const currentFirmwareVersion =
        document.querySelector<HTMLElement>(
          '#current-firmware-version',
        )

      if (currentFirmwareVersion) {
        currentFirmwareVersion.textContent =
          `v${version}`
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

/* =========================
   INITIAL LOAD AND AUTO REFRESH
========================= */

void refreshDashboard()
void refreshSensorMonitoring()
void refreshSensorHistoryChart()
void refreshFirmwareVersion()

window.setInterval(() => {
  void refreshDashboard()
}, 5000)

window.setInterval(() => {
  void refreshSensorMonitoring()
}, 5000)

window.setInterval(() => {
  void refreshSensorHistoryChart()
}, 5000)
