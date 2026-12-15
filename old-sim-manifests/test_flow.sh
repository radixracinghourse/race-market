#!/bin/bash
# Manual walkthrough of the RaceMarket flow using resim.
set -e

resim reset

OWNER=$(resim new-account | tee /tmp/owner.out)
OWNER_ADDR=$(grep "Account component address" /tmp/owner.out | awk '{print $NF}')

BETTOR=$(resim new-account | tee /tmp/bettor.out)
BETTOR_ADDR=$(grep "Account component address" /tmp/bettor.out | awk '{print $NF}')

TOTE_RES=$(resim new-token-fixed 1000000 --name TOTE | grep "Resource" | awk '{print $NF}')

resim publish . | tee /tmp/publish.out
PKG=$(grep "Package" /tmp/publish.out | awk '{print $NF}')

resim call-function $PKG RaceMarket instantiate $TOTE_RES

# Inspect the receipt above for: component address, owner badge resource,
# oracle badge resource — then continue manually with:
#
# resim call-method <RACE_MARKET> create_race "[1u8,2u8,3u8,4u8]" <close_time_unix>
# resim call-method <RACE_MARKET> place_bet <race_id> 4u8 50,$TOTE_RES
# resim call-method <RACE_MARKET> submit_result <race_id> 4u8 1u8 2u8
# (wait 10 min sim time, or adjust DISPUTE_WINDOW_SECONDS down for local testing)
# resim call-method <RACE_MARKET> finalize <race_id>
# resim call-method <RACE_MARKET> claim <bet_receipt_nft>

echo "Setup done. Grab addresses from the instantiate receipt above and continue manually."
