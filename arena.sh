#!/usr/bin/env bash
# arena.sh — helper for deploying / operating Radix Arena from Termux.
#
#   ./arena.sh set KEY VALUE        save an address/setting
#   ./arena.sh show                 show saved settings
#   ./arena.sh manifest NAME [K=V]  print a filled transaction manifest
#                                   (also saved to Download/radix-deploy)
#   ./arena.sh server-env           write ~/race-scraper/.env from settings
#   ./arena.sh frontend             write addresses into ~/race-frontend
#   ./arena.sh check                sanity-check every saved address
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CONF="${ARENA_CONF:-$HOME/radix-arena.env}"
KEYFILE="${ARENA_KEYFILE:-$HOME/.oracle-key-mainnet.txt}"
OUTDIR="$HOME/storage/downloads/radix-deploy"
KEYS="NETWORK PACKAGE OWNER_ACCOUNT SERVER_ACCOUNT DAPP_DEF COMPONENT OWNER_BADGE OPERATOR_BADGE ORACLE_BADGE RECEIPT API_BASE WEBSITE ICON_URL SERVER_XRD UPSTASH_REDIS_REST_URL UPSTASH_REDIS_REST_TOKEN"

touch "$CONF"; chmod 600 "$CONF"
# shellcheck disable=SC1090
. "$CONF"
NETWORK="${NETWORK:-mainnet}"
WEBSITE="${WEBSITE:-https://radixarena.lol}"
ICON_URL="${ICON_URL:-https://radixarena.lol/file_00000000f8cc8208b4cf342c8b3b67c3.png}"
SERVER_XRD="${SERVER_XRD:-300}"
if [ "$NETWORK" = "mainnet" ]; then
  XRD="resource_rdx1tknxxxxxxxxxradxrdxxxxxxxxx009923554798xxxxxxxxxradxrd"; HRP="rdx"
else
  XRD="resource_tdx_2_1tknxxxxxxxxxradxrdxxxxxxxxx009923554798xxxxxxxxxtfd2jc"; HRP="tdx_2_"
fi
# Server account comes from the generated key file if not set by hand.
if [ -z "${SERVER_ACCOUNT:-}" ] && [ -f "$KEYFILE" ]; then
  SERVER_ACCOUNT="$(grep "Account Address" "$KEYFILE" | awk '{print $NF}')"
fi

need() { for k in "$@"; do [ -n "${!k:-}" ] || { echo "❌ $k belum di-set. Jalankan: ./arena.sh set $k <nilai>"; exit 1; }; done; }

case "${1:-help}" in
  set)
    [ $# -eq 3 ] || { echo "pakai: ./arena.sh set KEY VALUE"; exit 1; }
    grep -v "^$2=" "$CONF" > "$CONF.tmp" || true
    printf '%s=%q\n' "$2" "$3" >> "$CONF.tmp"; mv "$CONF.tmp" "$CONF"; chmod 600 "$CONF"
    echo "✅ $2 disimpan" ;;
  show)
    for k in $KEYS; do
      v="${!k:-}"
      case "$k" in *TOKEN*) [ -n "$v" ] && v="***";; esac
      printf '%-24s %s\n' "$k" "${v:-(kosong)}"
    done ;;
  check)
    bad=0
    for k in PACKAGE OWNER_ACCOUNT SERVER_ACCOUNT DAPP_DEF COMPONENT OWNER_BADGE OPERATOR_BADGE ORACLE_BADGE RECEIPT; do
      v="${!k:-}"; [ -z "$v" ] && { echo "… $k kosong"; continue; }
      case "$v" in *_"$HRP"1*) echo "✅ $k";; *) echo "❌ $k bukan alamat $NETWORK: $v"; bad=1;; esac
    done
    [ "${OWNER_ACCOUNT:-x}" != "${SERVER_ACCOUNT:-y}" ] || { echo "❌ OWNER_ACCOUNT tidak boleh sama dengan SERVER_ACCOUNT"; bad=1; }
    exit $bad ;;
  manifest)
    [ $# -ge 2 ] || { echo "pakai: ./arena.sh manifest NAMA [KEY=VALUE]"; ls "$HERE/manifests"; exit 1; }
    f="$HERE/manifests/$2.rtm"; [ -f "$f" ] || { echo "tidak ada: $f"; ls "$HERE/manifests"; exit 1; }
    shift 2
    for kv in "$@"; do export "${kv%%=*}=${kv#*=}"; done
    out="$(cat "$f")"
    for k in $KEYS XRD RACE_ID AMOUNT; do v="${!k:-}"; [ -n "$v" ] && out="${out//\{$k\}/$v}"; done
    if echo "$out" | grep -q '{[A-Z_]*}'; then
      echo "❌ Masih ada yang kosong:"; echo "$out" | grep -o '{[A-Z_]*}' | sort -u; exit 1
    fi
    mkdir -p "$OUTDIR"; name="$(basename "$f" .rtm)"
    echo "$out" > "$OUTDIR/$name.txt"
    echo "$out"
    echo; echo "📄 Tersimpan juga di Download/radix-deploy/$name.txt" ;;
  server-env)
    need COMPONENT OPERATOR_BADGE ORACLE_BADGE SERVER_ACCOUNT
    [ -f "$KEYFILE" ] || { echo "❌ Key file $KEYFILE tidak ada"; exit 1; }
    PK="$(grep "Private Key" "$KEYFILE" | awk '{print $NF}')"
    ENVF="$HOME/race-scraper/.env"
    [ -f "$ENVF" ] && cp "$ENVF" "$ENVF.bak.$(date +%s)"
    cat > "$ENVF" <<EOF
RADIX_NETWORK=$NETWORK
RACE_MARKET_COMPONENT=$COMPONENT
OPERATOR_BADGE=$OPERATOR_BADGE
ORACLE_BADGE=$ORACLE_BADGE
ORACLE_ACCOUNT=$SERVER_ACCOUNT
ORACLE_PRIVATE_KEY=$PK
TOTE_RESOURCE=$XRD
UPSTASH_REDIS_REST_URL=${UPSTASH_REDIS_REST_URL:-}
UPSTASH_REDIS_REST_TOKEN=${UPSTASH_REDIS_REST_TOKEN:-}
ALLOWED_ORIGINS=$WEBSITE,https://www.${WEBSITE#https://}
EOF
    chmod 600 "$ENVF"
    echo "✅ $ENVF ditulis (private key disensor di bawah):"
    sed -E 's/^(ORACLE_PRIVATE_KEY|UPSTASH_REDIS_REST_TOKEN)=.+/\1=***/' "$ENVF" ;;
  frontend)
    need COMPONENT RECEIPT DAPP_DEF API_BASE
    FE="$HOME/race-frontend"
    sed -i -E \
      -e "s|^const NETWORK = \".*\";|const NETWORK = \"$NETWORK\";|" \
      -e "s|^const API_BASE = \".*\";|const API_BASE = \"$API_BASE\";|" \
      -e "s|^const RACE_MARKET_COMPONENT = \".*\";|const RACE_MARKET_COMPONENT = \"$COMPONENT\";|" \
      -e "s|^const RECEIPT_RESOURCE = \".*\";|const RECEIPT_RESOURCE = \"$RECEIPT\";|" \
      -e "s|^const DAPP_DEFINITION = \".*\";|const DAPP_DEFINITION = \"$DAPP_DEF\";|" \
      "$FE/index.html"
    cat > "$FE/.well-known/radix.json" <<EOF
{
  "dApps": [
    {
      "dAppDefinitionAddress": "$DAPP_DEF"
    }
  ]
}
EOF
    echo "✅ Frontend diperbarui:"
    grep -nE '^const (NETWORK|API_BASE|RACE_MARKET_COMPONENT|RECEIPT_RESOURCE|DAPP_DEFINITION) ' "$FE/index.html"
    cat "$FE/.well-known/radix.json" ;;
  *)
    sed -n '2,10p' "$0" ;;
esac
