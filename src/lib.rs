use scrypto::prelude::*;

// ---------------------------------------------------------------
// Radix Arena — RaceMarket v2 (mainnet-ready)
//
// Parimutuel pool betting on real horse races.
//   * Each race has its own vault, holding only that race's token.
//   * Winners split the pool 3:2:1 (1st / 2nd / 3rd), after a 5% fee.
//   * Non-runners (horses withdrawn after bets were placed) are
//     refunded 1:1 and excluded from the prize pool.
//   * If nobody backed any of the top 3, everyone is refunded and no
//     fee is taken.
//   * Cancelled races refund every ticket 1:1 — funds can never get
//     stuck in the contract.
//
// Roles:
//   OWNER    (owner badge, kept in the owner's personal wallet)
//            withdraw fees, rotate operator/oracle, set metadata.
//   operator (badge held by the backend server)
//            create / close / cancel races.
//   oracle   (badge held by the backend server)
//            submit race results.
// ---------------------------------------------------------------

const DISPUTE_WINDOW_SECONDS: i64 = 600; // 10 minutes
const PLATFORM_FEE_PERCENT: Decimal = dec!("0.05"); // 5%
const MAX_HORSES: usize = 40;

#[derive(ScryptoSbor, Clone, Copy, PartialEq, Eq, Debug)]
pub enum RaceStatus {
    Open,
    Closed,
    ResultSubmitted,
    Finalized,
    Cancelled,
}

#[derive(ScryptoSbor)]
pub struct Race {
    pub horses: Vec<u8>,
    pub close_time: i64,
    pub payment_resource: ResourceAddress,
    pub vault: Vault,
    pub horse_stakes: HashMap<u8, Decimal>,
    pub total_pool: Decimal,
    pub status: RaceStatus,
    pub result: Option<(u8, u8, u8)>,
    pub non_runners: Vec<u8>,
    pub result_submitted_at: i64,
    /// Stakes on non-runners — returned 1:1, never part of the prize.
    pub refund_pool: Decimal,
    /// Prize pool after fee (excludes refund_pool).
    pub finalized_pool: Decimal,
    pub weighted_total: Decimal,
    /// True when nobody backed a placed horse: every ticket refunded.
    pub refund_all: bool,
}

#[derive(ScryptoSbor, NonFungibleData)]
pub struct BetReceipt {
    pub race_id: u64,
    pub horse_id: u8,
    pub stake: Decimal,
    pub payment_resource: ResourceAddress,
}

fn now_secs() -> i64 {
    Clock::current_time_rounded_to_seconds().seconds_since_unix_epoch
}

fn stake_of(stakes: &HashMap<u8, Decimal>, horse: u8) -> Decimal {
    stakes.get(&horse).copied().unwrap_or(Decimal::ZERO)
}

#[blueprint]
mod race_market {

    enable_method_auth! {
        roles {
            operator => updatable_by: [OWNER];
            oracle => updatable_by: [OWNER];
        },
        methods {
            place_bet => PUBLIC;
            claim => PUBLIC;
            finalize => PUBLIC;
            close_if_expired => PUBLIC;
            get_info => PUBLIC;
            create_race => restrict_to: [operator, OWNER];
            close_race => restrict_to: [operator, OWNER];
            cancel_race => restrict_to: [operator, OWNER];
            submit_result => restrict_to: [oracle];
            withdraw_platform_fees => restrict_to: [OWNER];
        }
    }

    struct RaceMarket {
        receipt_manager: ResourceManager,
        owner_badge: ResourceAddress,
        operator_badge: ResourceAddress,
        oracle_badge: ResourceAddress,
        races: KeyValueStore<u64, Race>,
        next_race_id: u64,
        platform_fee_vaults: KeyValueStore<ResourceAddress, Vault>,
    }

    impl RaceMarket {
        /// Returns (component, owner badge, operator badge, oracle badge).
        pub fn instantiate() -> (Global<RaceMarket>, Bucket, Bucket, Bucket) {
            let owner_badge = ResourceBuilder::new_fungible(OwnerRole::None)
                .divisibility(DIVISIBILITY_NONE)
                .metadata(metadata! { init { "name" => "Radix Arena Owner Badge", locked; } })
                .mint_initial_supply(1);

            let operator_badge = ResourceBuilder::new_fungible(OwnerRole::None)
                .divisibility(DIVISIBILITY_NONE)
                .metadata(metadata! { init { "name" => "Radix Arena Operator Badge", locked; } })
                .mint_initial_supply(1);

            let oracle_badge = ResourceBuilder::new_fungible(OwnerRole::None)
                .divisibility(DIVISIBILITY_NONE)
                .metadata(metadata! { init { "name" => "Radix Arena Oracle Badge", locked; } })
                .mint_initial_supply(1);

            let owner_rule = rule!(require(owner_badge.resource_address()));
            let operator_rule = rule!(require(operator_badge.resource_address()));
            let oracle_rule = rule!(require(oracle_badge.resource_address()));

            let (address_reservation, component_address) =
                Runtime::allocate_component_address(BlueprintId::new(
                    &Runtime::package_address(),
                    "RaceMarket",
                ));
            let self_rule = rule!(require(global_caller(component_address)));

            let receipt_manager = ResourceBuilder::new_ruid_non_fungible::<BetReceipt>(OwnerRole::Updatable(owner_rule.clone()))
                .metadata(metadata! { init { "name" => "Radix Arena Bet Receipt", updatable; } })
                .mint_roles(mint_roles! {
                    minter => self_rule.clone();
                    minter_updater => rule!(deny_all);
                })
                .burn_roles(burn_roles! {
                    burner => self_rule;
                    burner_updater => rule!(deny_all);
                })
                .create_with_no_initial_supply();

            let owner_badge_address = owner_badge.resource_address();
            let operator_badge_address = operator_badge.resource_address();
            let oracle_badge_address = oracle_badge.resource_address();

            let component = Self {
                receipt_manager: receipt_manager.into(),
                owner_badge: owner_badge_address,
                operator_badge: operator_badge_address,
                oracle_badge: oracle_badge_address,
                races: KeyValueStore::new(),
                next_race_id: 0,
                platform_fee_vaults: KeyValueStore::new(),
            }
            .instantiate()
            .prepare_to_globalize(OwnerRole::Fixed(owner_rule))
            .roles(roles! {
                operator => operator_rule;
                oracle => oracle_rule;
            })
            .metadata(metadata! {
                roles {
                    metadata_setter => rule!(require(owner_badge_address));
                    metadata_setter_updater => rule!(require(owner_badge_address));
                    metadata_locker => rule!(require(owner_badge_address));
                    metadata_locker_updater => rule!(require(owner_badge_address));
                },
                init {
                    "name" => "Radix Arena", updatable;
                    "description" => "Parimutuel horse racing pools on Radix", updatable;
                }
            })
            .with_address(address_reservation)
            .globalize();

            (component, owner_badge.into(), operator_badge.into(), oracle_badge.into())
        }

        /// (owner badge, operator badge, oracle badge, bet receipt, next race id)
        pub fn get_info(&self) -> (ResourceAddress, ResourceAddress, ResourceAddress, ResourceAddress, u64) {
            (
                self.owner_badge,
                self.operator_badge,
                self.oracle_badge,
                self.receipt_manager.address(),
                self.next_race_id,
            )
        }

        pub fn create_race(&mut self, horses: Vec<u8>, close_time: i64, payment_resource: ResourceAddress) -> u64 {
            assert!(!horses.is_empty() && horses.len() <= MAX_HORSES, "Invalid horse list");
            let mut unique = horses.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), horses.len(), "Duplicate horse numbers");
            assert!(payment_resource.is_fungible(), "Payment token must be fungible");
            assert!(close_time > now_secs(), "close_time must be in the future");

            let race_id = self.next_race_id;
            self.next_race_id += 1;

            self.races.insert(race_id, Race {
                horses,
                close_time,
                payment_resource,
                vault: Vault::new(payment_resource),
                horse_stakes: HashMap::new(),
                total_pool: Decimal::ZERO,
                status: RaceStatus::Open,
                result: None,
                non_runners: Vec::new(),
                result_submitted_at: 0,
                refund_pool: Decimal::ZERO,
                finalized_pool: Decimal::ZERO,
                weighted_total: Decimal::ZERO,
                refund_all: false,
            });

            race_id
        }

        pub fn close_race(&mut self, race_id: u64) {
            let mut race = self.races.get_mut(&race_id).expect("Race not found");
            assert_eq!(race.status, RaceStatus::Open, "Race is not open");
            race.status = RaceStatus::Closed;
        }

        pub fn close_if_expired(&mut self, race_id: u64) {
            let mut race = self.races.get_mut(&race_id).expect("Race not found");
            if race.status == RaceStatus::Open && now_secs() >= race.close_time {
                race.status = RaceStatus::Closed;
            }
        }

        pub fn place_bet(&mut self, race_id: u64, horse_id: u8, payment: Bucket) -> Bucket {
            let mut race = self.races.get_mut(&race_id).expect("Race not found");
            assert_eq!(payment.resource_address(), race.payment_resource, "Wrong token for this race");
            assert_eq!(race.status, RaceStatus::Open, "Betting is not open for this race");
            assert!(now_secs() < race.close_time, "Betting has closed for this race");
            assert!(race.horses.contains(&horse_id), "Invalid horse number");

            let stake = payment.amount();
            assert!(stake > Decimal::ZERO, "Stake must be positive");
            race.vault.put(payment);

            *race.horse_stakes.entry(horse_id).or_insert(Decimal::ZERO) += stake;
            race.total_pool += stake;

            let payment_resource = race.payment_resource;
            self.receipt_manager.mint_ruid_non_fungible(BetReceipt {
                race_id,
                horse_id,
                stake,
                payment_resource,
            })
        }

        /// `non_runners` — horses that were withdrawn after the race was
        /// created. Their backers are refunded 1:1. Pass an empty list
        /// when there are none.
        pub fn submit_result(&mut self, race_id: u64, first: u8, second: u8, third: u8, non_runners: Vec<u8>) {
            let mut race = self.races.get_mut(&race_id).expect("Race not found");
            assert!(
                race.status == RaceStatus::Open || race.status == RaceStatus::Closed,
                "Race already has a result, is finalized, or was cancelled"
            );
            assert!(now_secs() >= race.close_time, "Race has not started yet");
            assert!(first != second && first != third && second != third, "Placed horses must be different");
            assert!(race.horses.contains(&first), "Unknown horse in 1st");
            assert!(race.horses.contains(&second), "Unknown horse in 2nd");
            assert!(race.horses.contains(&third), "Unknown horse in 3rd");

            let mut nr = non_runners.clone();
            nr.sort();
            nr.dedup();
            for h in nr.iter() {
                assert!(race.horses.contains(h), "Unknown non-runner");
                assert!(*h != first && *h != second && *h != third, "A placed horse cannot be a non-runner");
            }

            race.result = Some((first, second, third));
            race.non_runners = nr;
            race.result_submitted_at = now_secs();
            race.status = RaceStatus::ResultSubmitted;
        }

        pub fn finalize(&mut self, race_id: u64) {
            let mut race = self.races.get_mut(&race_id).expect("Race not found");
            assert_eq!(race.status, RaceStatus::ResultSubmitted, "Race is not ready to finalize");
            assert!(
                now_secs() >= race.result_submitted_at + DISPUTE_WINDOW_SECONDS,
                "Dispute window has not elapsed yet"
            );

            let (first, second, third) = race.result.expect("Result missing");
            let s1 = stake_of(&race.horse_stakes, first);
            let s2 = stake_of(&race.horse_stakes, second);
            let s3 = stake_of(&race.horse_stakes, third);
            let mut refund_pool = Decimal::ZERO;
            for h in race.non_runners.iter() {
                refund_pool += stake_of(&race.horse_stakes, *h);
            }

            let weighted_total = s1 * dec!(3) + s2 * dec!(2) + s3;
            let prize_base = race.total_pool - refund_pool;

            race.refund_pool = refund_pool;
            race.weighted_total = weighted_total;

            if weighted_total == Decimal::ZERO {
                // Nobody backed a placed horse — refund everyone, no fee.
                race.refund_all = true;
                race.finalized_pool = Decimal::ZERO;
                race.status = RaceStatus::Finalized;
                return;
            }

            let fee = prize_base * PLATFORM_FEE_PERCENT;
            let mut fee_taken = Decimal::ZERO;
            if fee > Decimal::ZERO {
                let fee_bucket = race.vault.take_advanced(fee, WithdrawStrategy::Rounded(RoundingMode::ToZero));
                fee_taken = fee_bucket.amount();
                let resource = race.payment_resource;
                let mut fee_vault = self.platform_fee_vaults.get_mut(&resource);
                match fee_vault {
                    Some(ref mut v) => v.put(fee_bucket),
                    None => {
                        drop(fee_vault);
                        let mut new_vault = Vault::new(resource);
                        new_vault.put(fee_bucket);
                        self.platform_fee_vaults.insert(resource, new_vault);
                    }
                }
            }

            race.finalized_pool = prize_base - fee_taken;
            race.status = RaceStatus::Finalized;
        }

        /// Burns one bet receipt and pays out what it is owed:
        ///   * Cancelled race      -> stake back
        ///   * Non-runner / refund_all -> stake back
        ///   * Placed horse        -> weighted share of the prize pool
        ///   * Anything else       -> empty bucket (losing ticket)
        pub fn claim(&mut self, receipt: Bucket) -> Bucket {
            assert_eq!(receipt.resource_address(), self.receipt_manager.address(), "Not a valid receipt");
            assert_eq!(receipt.amount(), Decimal::ONE, "Expected exactly one receipt");

            let data: BetReceipt = receipt.as_non_fungible().non_fungible().data();
            let mut race = self.races.get_mut(&data.race_id).expect("Race not found");

            let payout = match race.status {
                RaceStatus::Cancelled => data.stake,
                RaceStatus::Finalized => {
                    if race.refund_all || race.non_runners.contains(&data.horse_id) {
                        data.stake
                    } else {
                        let (first, second, third) = race.result.expect("Result missing");
                        let weight = if data.horse_id == first {
                            dec!(3)
                        } else if data.horse_id == second {
                            dec!(2)
                        } else if data.horse_id == third {
                            dec!(1)
                        } else {
                            Decimal::ZERO
                        };
                        if weight > Decimal::ZERO && race.weighted_total > Decimal::ZERO {
                            data.stake * weight * race.finalized_pool / race.weighted_total
                        } else {
                            Decimal::ZERO
                        }
                    }
                }
                _ => panic!("Race is not settled yet"),
            };

            receipt.burn();

            if payout > Decimal::ZERO {
                race.vault.take_advanced(payout, WithdrawStrategy::Rounded(RoundingMode::ToZero))
            } else {
                Bucket::new(data.payment_resource)
            }
        }

        /// Cancels a race that is not finalized yet. Every ticket can
        /// then be claimed back 1:1. Also serves as the dispute action
        /// during the 10-minute window after a result is submitted.
        pub fn cancel_race(&mut self, race_id: u64) {
            let mut race = self.races.get_mut(&race_id).expect("Race not found");
            assert!(
                race.status != RaceStatus::Finalized && race.status != RaceStatus::Cancelled,
                "Race already finalized or cancelled"
            );
            race.status = RaceStatus::Cancelled;
        }

        pub fn withdraw_platform_fees(&mut self, resource: ResourceAddress, amount: Decimal) -> Bucket {
            let mut fee_vault = self.platform_fee_vaults.get_mut(&resource).expect("No fees collected in this resource");
            fee_vault.take(amount)
        }
    }
}
