# Radix Arena — Cara Kerja & Panduan Deploy Mainnet

## 1. Cara kerja (gambaran besar)

```
 Racing Post / Sporting Life           Radix Ledger (mainnet)
          │ scrape (Puppeteer)                 ▲
          ▼                                    │ transaksi (operator/oracle badge)
 ┌──────────────────────┐   create_race / submit_result / finalize / cancel
 │ BACKEND race-scraper │──────────────────────┘
 │ (Railway, Node.js)   │◄── baca state race (Gateway API)
 │ + Upstash Redis      │
 └─────────▲────────────┘
           │ API (jadwal, pool, hasil)
 ┌─────────┴────────────┐        place_bet / claim (ditandatangani user)
 │ FRONTEND index.html  │──────────────► Radix Wallet ──► Ledger
 │ (Cloudflare)         │
 └──────────────────────┘
```

**Smart contract `RaceMarket`** (folder `race-market`)
- Setiap race punya vault sendiri. User bertaruh XRD ke satu kuda dan mendapat NFT **Bet Receipt**.
- Setelah race selesai, oracle mengirim hasil (juara 1, 2, 3 + daftar non-runner).
- Ada **jeda 10 menit** (dispute window). Kalau hasilnya salah, owner/operator bisa `cancel_race`, dan semua taruhan dikembalikan.
- Setelah jeda, `finalize`: fee 5% diambil, sisanya dibagi ke pemegang tiket juara 1/2/3 dengan bobot **3:2:1** sesuai porsi taruhan.
- User menukar tiket di **My Bets**: CLAIM (menang), REFUND (dikembalikan), atau BURN (kalah).
- Refund penuh tanpa fee kalau: race dibatalkan, kudanya non-runner, atau tidak ada yang bertaruh di kuda juara 1–3.

**Role / badge**
| Badge | Dipegang | Bisa apa |
|---|---|---|
| Owner Badge | wallet pribadimu | tarik fee, ganti operator/oracle, set metadata, cancel race |
| Operator Badge | akun server | buat, tutup, dan cancel race |
| Oracle Badge | akun server | kirim hasil race |

Kalau server sampai di-hack, pelaku **tidak bisa** menarik fee. Owner badge tetap aman di wallet-mu.

**Backend (`race-scraper`)**
- Jam 06.00 UK: mengambil jadwal hari ini dari Racing Post.
- Race dibuat on-chain **saat pertama kali dibuka** di website (mode *lazy*). Ini menghemat fee; race tanpa pengunjung tidak memakan biaya.
- Setiap 30 detik: untuk race yang sudah lewat jam start, backend mengambil hasil dari Racing Post, mencocokkannya dengan Sporting Life, lalu menjalankan `submit_result`.
  - Race tanpa taruhan dilewati (tanpa fee).
  - Hasil ditolak kontrak, atau 4 jam berlalu tanpa hasil yang pasti: race di-`cancel` otomatis, dan semua taruhan bisa di-refund.
- Setiap 2 menit: race yang jeda 10 menitnya sudah lewat di-`finalize`.
- Semua state disimpan di Upstash Redis, jadi aman walaupun server restart.
- `GET /api/status`: cek kesehatan dan saldo XRD akun server.

**Frontend (`race-frontend`)**: satu file `index.html`. Semua konfigurasi ada di blok `DEPLOYMENT CONFIG` dan diisi otomatis oleh `arena.sh frontend`.

---

## 2. Yang perlu disiapkan

- Radix Wallet (mode **Mainnet**) dengan 2 akun:
  - **Owner**: akun pribadimu, memegang Owner Badge dan membayar deploy.
  - **dApp Definition**: akun BARU yang khusus untuk identitas dApp.
- XRD di akun Owner. Biaya deploy package biasanya puluhan XRD, dan jumlah pastinya ditampilkan wallet sebelum kamu tanda tangan. Tambah sekitar **300 XRD** untuk saldo server.
- Akun **GitHub** (repo baru `race-market`), **Railway** (akun baru), **Upstash** (Redis gratis).

Semua command dijalankan di Termux. `arena.sh` ada di folder `~/race-market`.

---

## 3. Langkah deploy mainnet

### A. Build kontrak (GitHub Actions, tanpa PC)
1. Buat repo baru `race-market` di github.com (private boleh).
2. Push folder ini:
   ```bash
   cd ~/race-market
   git add -A && git commit -m "RaceMarket v2 (mainnet)"
   git branch -M main
   git remote add origin https://github.com/radixracinghourse/race-market.git 2>/dev/null || true
   git push -u origin main
   ```
3. Buka tab **Actions** di repo. Tunggu job `build-and-test` selesai **dan hijau** (pertama kali butuh sekitar 15–25 menit).
   Kalau merah, kirim log-nya ke Claude. **Jangan deploy sebelum hijau.**
4. Download artifact `race-market-package` (berbentuk zip) dari halaman run tersebut, lalu ekstrak:
   ```bash
   pkg install -y unzip
   cd ~/storage/downloads && unzip -o race-market-package.zip -d radix-deploy && ls -la radix-deploy
   ```

### B. Kunci server + alamat dasar
```bash
cd ~/race-scraper
node generate-oracle-key.js mainnet ~/.oracle-key-mainnet.txt
cp ~/.oracle-key-mainnet.txt ~/storage/downloads/BACKUP-oracle-key-mainnet.txt   # pindahkan ke tempat aman, lalu HAPUS dari Download
cd ~/race-market
bash arena.sh set NETWORK mainnet
bash arena.sh set OWNER_ACCOUNT account_rdx1...      # akun pribadi
bash arena.sh set DAPP_DEF account_rdx1...           # akun dApp Definition (baru)
bash arena.sh show
```

### C. Deploy package
1. Buka **console.radixdlt.com**, sambungkan wallet (Mainnet), lalu pilih **Deploy Package**.
2. Upload `race_market.wasm` dan `race_market.rpd` dari folder `Download/radix-deploy`.
3. Pilih badge owner package (badge baru atau None; ini terpisah dari Owner Badge game). Tanda tangani, lalu salin alamat `package_rdx1...`.
   ```bash
   bash arena.sh set PACKAGE package_rdx1...
   ```

### D. Instantiate
```bash
bash arena.sh manifest 1_instantiate
```
Salin hasilnya, lalu di console buka **Send Raw Transaction**, tempel, dan tanda tangani dengan akun Owner.
Buka transaksinya di dashboard.radixdlt.com, lalu catat alamat-alamat ini:
```bash
bash arena.sh set COMPONENT component_rdx1...
bash arena.sh set OWNER_BADGE resource_rdx1...      # "Radix Arena Owner Badge"
bash arena.sh set OPERATOR_BADGE resource_rdx1...   # "Radix Arena Operator Badge"
bash arena.sh set ORACLE_BADGE resource_rdx1...     # "Radix Arena Oracle Badge"
bash arena.sh set RECEIPT resource_rdx1...          # "Radix Arena Bet Receipt"
bash arena.sh check
```

### E. Kirim badge + XRD ke server
```bash
bash arena.sh set SERVER_XRD 300
bash arena.sh manifest 2_send_badges_to_server     # tanda tangan dengan akun Owner
```

### F. Identitas dApp (supaya wallet menampilkan "verified")
```bash
bash arena.sh manifest 3_dapp_definition           # tanda tangan dengan akun dApp Definition
bash arena.sh manifest 4_link_component_to_dapp    # tanda tangan dengan akun Owner
```

### G. Upstash + backend
1. Di upstash.com, buat database **Redis**, lalu salin *REST URL* dan *REST TOKEN*.
   ```bash
   bash arena.sh set UPSTASH_REDIS_REST_URL https://....upstash.io
   bash arena.sh set UPSTASH_REDIS_REST_TOKEN xxxxx
   bash arena.sh server-env
   cd ~/race-scraper && npm install && npm run admin -- balance   # harus tampil saldo ±300 XRD
   ```
2. Push backend:
   ```bash
   cd ~/race-scraper && git add -A && git commit -m "mainnet-ready backend" && git push
   ```
3. Di Railway (akun baru): **New Project → Deploy from GitHub repo → `race-scrapper`**.
   - Buka **Variables → Raw Editor**, lalu tempel seluruh isi `.env`. Lihat isinya dengan `cat ~/race-scraper/.env`; isi ini RAHASIA, jangan dibagikan.
   - Buka **Settings → Networking → Generate Domain**, lalu salin URL-nya.
4. Cek: buka `https://<domain>/api/status`. Seharusnya tampil `network: mainnet`, saldo XRD, dan `persistence: upstash`.

### H. Frontend
```bash
cd ~/race-market
bash arena.sh set API_BASE https://<domain-railway>
bash arena.sh frontend
cd ~/race-frontend && git add -A && git commit -m "mainnet launch" && git push
```
Setelah itu Cloudflare akan deploy otomatis.

### I. Uji coba sebelum diumumkan
1. Buka radixarena.lol dan sambungkan wallet. Pastikan wallet menampilkan Radix Arena sebagai verified.
2. Pasang taruhan **1 XRD** di race berikutnya.
3. Tunggu sampai hasil masuk, lalu tunggu 10 menit sampai status FINALIZED. Klik CLAIM, REFUND, atau BURN.
4. Cek `/api/status` dan log Railway. Kalau semuanya normal, baru umumkan ke komunitas.

---

## 4. Operasional harian

| Kebutuhan | Cara |
|---|---|
| Cek kesehatan | buka `https://<api>/api/status` |
| Saldo server menipis (log `⚠️ low on XRD`) | kirim XRD ke alamat `SERVER_ACCOUNT` |
| Hasil salah (dalam 10 menit) | `cd ~/race-scraper && npm run admin -- cancel <id>`, atau `bash arena.sh manifest cancel_race RACE_ID=<id>` dengan owner badge |
| Lihat state race | `npm run admin -- race <id>` |
| Tarik fee platform | `bash arena.sh manifest withdraw_fees AMOUNT=<jumlah>` (akun Owner) |

## 5. Keamanan
- `~/.oracle-key-mainnet.txt` dan `.env` **jangan pernah** di-commit, di-screenshot, atau dibagikan.
- Owner Badge hanya ada **1**. Backup seed phrase wallet Owner. Kalau badge ini hilang, fee tidak bisa ditarik lagi.
- Kalau server bocor: pakai owner badge untuk mengganti role operator/oracle ke badge baru (minta bantuan Claude untuk manifest-nya), lalu buat key server baru.
- Kontrak belum diaudit pihak ketiga. Mulai dengan limit kecil dan pantau.

## 6. Latihan di Stokenet (opsional, sangat disarankan)
Langkahnya sama, tapi pakai config dan key terpisah:
```bash
export ARENA_CONF=~/radix-arena-stokenet.env ARENA_KEYFILE=~/.oracle-key-stokenet2.txt
bash arena.sh set NETWORK stokenet
node ~/race-scraper/generate-oracle-key.js stokenet ~/.oracle-key-stokenet2.txt
# ... ikuti B–I dengan stokenet-console.radixdlt.com
```
