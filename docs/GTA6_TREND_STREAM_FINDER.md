# GTA 6 Trend Radar, Stream Finder & Live Chat Watcher — Architecture Blueprint

Dokumen ini merangkum pola teknis dari `trends.py`, `streams.py`, dan `twitch.py` agar mudah diimplementasikan ke aplikasi download/cut YouTube lain maupun ke tab ingest `KlipAdja`.

---

## 1. Tujuan & Alur Kerja End-to-End

1. **Trend Radar (`youtube`)**: Cari video bertopik target (mis. `"gta 6"`) dalam 24 jam terakhir, urutkan berdasarkan **views per hour**, dan tandai video yang sudah punya YouTube **Most Replayed heatmap**.
2. **Live Stream Finder (`YouTube`, `Twitch`, `Kick`)**: Temukan stream live paling ramai berdasarkan **concurrent viewers** tanpa wajib API key Twitch.
3. **1-Click Download & Auto-Cut Trigger**: Pilih URL pemenang dari daftar -> kirim ke queue download (`yt-dlp`) -> download video + `live_chat` replay (jika VOD) atau rekam live stream sambil pantau lonjakan chat IRC -> skor momen -> cut `1080x1920`.

---

## 2. Module 1 — YouTube Trend Radar (`views / hour`)

### Query & Parameter `yt-dlp`
1. **Ambil playlist hasil pencarian terbaru** (`Upload date` sort parameter `&sp=CAI%253D`):
   ```bash
   yt-dlp --flat-playlist --dump-single-json --playlist-end 30 \
     "https://www.youtube.com/results?search_query=gta+6&sp=CAI%253D"
   ```
2. **Filter URL**:
   - Ambil `entry.url` / `https://www.youtube.com/watch?v={id}`.
   - Buang URL yang mengandung `/shorts/` agar hanya video long-form / VOD yang masuk pipeline clipping.
3. **Ambil metadata detail secara paralel** (batasi concurrency 4–6 worker agar tidak kena rate-limit):
   ```bash
   yt-dlp --skip-download --dump-single-json --no-warnings "<video_url>"
   ```
4. **Rumus Ranking (`views_per_hour`)**:
   ```text
   timestamp_sec = info.timestamp ?? info.release_timestamp
   skip jika info.is_live == true atau timestamp_sec kosong
   age_hours     = max(0.25, (now_unix - timestamp_sec) / 3600.0)
   skip jika age_hours > max_age_hours (default: 24)
   views_per_hr  = (info.view_count ?? 0) / age_hours
   has_heatmap   = info.heatmap != null && info.heatmap.length > 0
   ```
   Sort hasil descending berdasarkan `views_per_hr`.

---

## 3. Module 2 — Live Stream Finder (Keyless Multi-Platform)

### A. YouTube Live Streams
Gunakan filter YouTube **Live** (`&sp=EgJAAQ%253D%253D`):
```bash
yt-dlp --flat-playlist --dump-single-json --playlist-end 20 \
  "https://www.youtube.com/results?search_query=gta+6&sp=EgJAAQ%253D%253D"
```
Lalu `yt-dlp --skip-download --dump-single-json` paralel untuk setiap candidate (`is_live == true`). Ambil:
- `channel`: `info.channel ?? info.uploader`
- `title`: `info.title`
- `url`: `info.webpage_url`
- `viewers`: `info.concurrent_view_count`
- `live_for_sec`: `now_unix - (info.release_timestamp ?? info.timestamp)`

### B. Twitch Streams (Tanpa Account / Tanpa API Key)
Gunakan endpoint GraphQL publik web Twitch dengan Client-ID web publik yang sama dengan `yt-dlp`:
- **Endpoint**: `POST https://gql.twitch.tv/gql`
- **Header**: `Client-Id: kimne78kx3ncx6brgo4mv6wki5h1ko`

**Step 1 — Cari nama kategori akurat:**
```graphql
query($q: String!) {
  searchCategories(userQuery: $q, first: 5) {
    edges { node { ... on Game { name displayName } } }
  }
}
```
Fallback kategori jika search kosong: coba `"Grand Theft Auto VI"` dan `"GTA VI"`.

**Step 2 — Ambil stream teratas di kategori tersebut:**
```graphql
query($name: String!, $n: Int!) {
  game(name: $name) {
    displayName
    streams(first: $n) {
      edges {
        node {
          title
          viewersCount
          createdAt
          previewImageURL(width: 640, height: 360)
          broadcaster { login displayName }
        }
      }
    }
  }
}
```
*(Opsional: jika environment menyediakan `TWITCH_CLIENT_ID` & `TWITCH_TOKEN`, bisa pakai Helix API `/helix/games` + `/helix/streams`.)*

### C. Kick Streams (Best-Effort)
```http
GET https://kick.com/api/v2/channels?query=gta+6
User-Agent: Mozilla/5.0
```
Ambil item dengan field `livestream != null` (`slug`, `livestream.session_title`, `livestream.viewer_count`, URL `https://kick.com/{slug}`). Perlakukan opsional karena Cloudflare sering memblokir request server.

---

## 4. Module 3 — Live Chat Spike Watcher (Saat Recording Live)

Untuk menangkap momen chat meledak secara real-time selama stream direkam:

### Twitch Anonymous Read-Only IRC
Tidak membutuhkan OAuth token:
- **Host / Port**: `irc.chat.twitch.tv:6697` (TLS; fallback `6667` plain TCP jika TLS terblokir)
- **Login**:
  ```text
  NICK justinfan<5-digit-random>
  JOIN #<channel_login_lowercase>
  ```
- Jawab `PING ...` dengan `PONG ...`.
- Parse setiap `PRIVMSG #channel :text` menjadi event JSONL `{ "t": unix_ts, "user": "...", "text": "..." }`.

### YouTube VOD Chat Replay (Post-Live)
Saat mengunduh VOD via `yt-dlp`, tambahkan:
```bash
yt-dlp --skip-download --write-subs --sub-langs live_chat -o "live_chat" "<youtube_vod_url>"
```
Parse file `*.live_chat.json` (JSON Lines, ambil `replayChatItemAction.videoOffsetTimeMsec` dan teks di `actions`) lalu beri bobot `2.0` untuk pesan hype (`KEKW`, `LMAO`, `CLIP`, `OMG`, `NO WAY`, `WKWK`, `GILA`, `NGAKAK`, `🔥`, `💀`, `😂`, kata `w+`) dan `1.0` untuk pesan biasa -> smooth 10 detik -> z-score >= 0 -> smooth 3 detik.

---

## 5. Kontrak REST API (Siap Pakai untuk Backend & UI)

### `GET /api/discover/trends?query=gta+6&hours=24&limit=30`
```json
{
  "query": "gta 6",
  "hours": 24,
  "items": [
    {
      "platform": "youtube",
      "title": "GTA 6 Hidden Details Nobody Found!",
      "channel": "CreatorName",
      "url": "https://www.youtube.com/watch?v=...",
      "views": 185400,
      "age_hours": 4.2,
      "views_per_hour": 44142.8,
      "duration_sec": 1120,
      "has_heatmap": true
    }
  ]
}
```

### `GET /api/discover/streams?query=gta+6&limit=20`
```json
{
  "query": "gta 6",
  "items": [
    {
      "platform": "Twitch",
      "channel": "xqc",
      "title": "GTA 6 DAY 1 PLAYTHROUGH",
      "url": "https://twitch.tv/xqc",
      "viewers": 62400,
      "live_for": "2h14m",
      "preview_url": "https://static-cdn.jtvnw.net/previews-ttv/live_user_xqc-640x360.jpg"
    }
  ]
}
```

### Integrasi ke `IngestPanel` (`POST /api/projects`)
Di UI tab **Radar / Live**, setiap baris menampilkan:
- Badge platform + thumbnail + `views/h` (atau jumlah `viewers` live) + badge `Most Replayed` jika `has_heatmap == true`.
- Tombol **Download & Cut**: memanggil `POST /api/projects` dengan `{ "source_type": "youtube", "source_url": item.url, "title": item.title }`.

---

## 6. Guardrail & Reliability Notes

1. **Cache TTL**: Simpan hasil `trends` dan `streams` di memory/SQLite minimal **5–15 menit** per `(query, hours)` untuk mencegah IP throttling dari YouTube.
2. **Concurrency & Timeout**: Batasi worker detail `yt-dlp` maksimal **4–6 paralel**, timeout per video **15 detik**, dan keseluruhan request radar **<= 45 detik**.
3. **Resilience Skema Eksternal**: Field GraphQL Twitch atau search filter `&sp=` YouTube dapat berubah sewaktu-waktu; bungkus setiap sumber (`YouTube`, `Twitch`, `Kick`) dalam error isolation agar kegagalan satu platform tidak menjatuhkan hasil platform lainnya.
4. **Update `yt-dlp`**: Sediakan opsi auto-update `yt-dlp` karena extractor YouTube dan Twitch web GQL bergantung pada update rutin `yt-dlp`.
