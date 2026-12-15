use scrypto_test::prelude::*;

// Start of simulated time: 2023-11-14 (any fixed past date works).
const T0_MS: i64 = 1_700_000_000_000;
const T0: i64 = T0_MS / 1000;

struct Env {
    ledger: DefaultLedgerSimulator,
    round: u64,
    owner_pk: Secp256k1PublicKey,
    owner: ComponentAddress,
    component: ComponentAddress,
    owner_badge: ResourceAddress,
    operator_badge: ResourceAddress,
    oracle_badge: ResourceAddress,
    receipt: ResourceAddress,
}

struct Bettor {
    pk: Secp256k1PublicKey,
    account: ComponentAddress,
}

impl Env {
    fn new() -> Self {
        let mut ledger = LedgerSimulatorBuilder::new().build();
        let (owner_pk, _sk, owner) = ledger.new_allocated_account();
        let package = ledger.compile_and_publish(this_package!());

        let mut env_round = 1u64;
        ledger.advance_to_round_at_timestamp(Round::of(env_round), T0_MS);
        env_round += 1;

        let manifest = ManifestBuilder::new()
            .lock_fee_from_faucet()
            .call_function(package, "RaceMarket", "instantiate", manifest_args!())
            .try_deposit_entire_worktop_or_abort(owner, None)
            .build();
        let receipt = ledger.execute_manifest(manifest, vec![]);
        let component = receipt.expect_commit_success().new_component_addresses()[0];

        let manifest = ManifestBuilder::new()
            .lock_fee_from_faucet()
            .call_method(component, "get_info", manifest_args!())
            .build();
        let receipt = ledger.execute_manifest(manifest, vec![]);
        let (owner_badge, operator_badge, oracle_badge, receipt_res, _next): (
            ResourceAddress,
            ResourceAddress,
            ResourceAddress,
            ResourceAddress,
            u64,
        ) = receipt.expect_commit_success().output(1);

        Self {
            ledger,
            round: env_round,
            owner_pk,
            owner,
            component,
            owner_badge,
            operator_badge,
            oracle_badge,
            receipt: receipt_res,
        }
    }

    fn set_time(&mut self, unix_secs: i64) {
        self.ledger
            .advance_to_round_at_timestamp(Round::of(self.round), unix_secs * 1000);
        self.round += 1;
    }

    fn sign(&self) -> Vec<NonFungibleGlobalId> {
        vec![NonFungibleGlobalId::from_public_key(&self.owner_pk)]
    }

    fn create_race(&mut self, horses: Vec<u8>, close_time: i64) -> u64 {
        let manifest = ManifestBuilder::new()
            .lock_fee_from_faucet()
            .create_proof_from_account_of_amount(self.owner, self.operator_badge, dec!(1))
            .call_method(self.component, "create_race", manifest_args!(horses, close_time, XRD))
            .build();
        let receipt = self.ledger.execute_manifest(manifest, self.sign());
        receipt.expect_commit_success().output(2)
    }

    fn call_with_badge(&mut self, badge: ResourceAddress, method: &str, args: ManifestArgs) -> TransactionReceipt {
        let manifest = ManifestBuilder::new()
            .lock_fee_from_faucet()
            .create_proof_from_account_of_amount(self.owner, badge, dec!(1))
            .call_method(self.component, method, args)
            .try_deposit_entire_worktop_or_abort(self.owner, None)
            .build();
        self.ledger.execute_manifest(manifest, self.sign())
    }

    fn submit_result(&mut self, race_id: u64, a: u8, b: u8, c: u8, nr: Vec<u8>) -> TransactionReceipt {
        let badge = self.oracle_badge;
        self.call_with_badge(badge, "submit_result", manifest_args!(race_id, a, b, c, nr))
    }

    fn finalize(&mut self, race_id: u64) -> TransactionReceipt {
        let manifest = ManifestBuilder::new()
            .lock_fee_from_faucet()
            .call_method(self.component, "finalize", manifest_args!(race_id))
            .build();
        self.ledger.execute_manifest(manifest, vec![])
    }

    fn new_bettor(&mut self) -> Bettor {
        let (pk, _sk, account) = self.ledger.new_allocated_account();
        Bettor { pk, account }
    }

    fn bet(&mut self, who: &Bettor, race_id: u64, horse: u8, amount: Decimal) -> TransactionReceipt {
        let component = self.component;
        let manifest = ManifestBuilder::new()
            .lock_fee_from_faucet()
            .get_free_xrd_from_faucet()
            .take_from_worktop(XRD, amount, "stake")
            .call_method_with_name_lookup(component, "place_bet", |lookup| {
                (race_id, horse, lookup.bucket("stake"))
            })
            .try_deposit_entire_worktop_or_abort(who.account, None)
            .build();
        self.ledger
            .execute_manifest(manifest, vec![NonFungibleGlobalId::from_public_key(&who.pk)])
    }

    /// Claims every receipt the bettor holds; returns XRD received.
    fn claim_all(&mut self, who: &Bettor) -> Decimal {
        let count = self.ledger.get_component_balance(who.account, self.receipt);
        let before = self.ledger.get_component_balance(who.account, XRD);
        let mut i = 0;
        while Decimal::from(i) < count {
            let component = self.component;
            let receipt_res = self.receipt;
            let manifest = ManifestBuilder::new()
                .lock_fee_from_faucet()
                .withdraw_from_account(who.account, receipt_res, dec!(1))
                .take_all_from_worktop(receipt_res, "r")
                .call_method_with_name_lookup(component, "claim", |lookup| (lookup.bucket("r"),))
                .try_deposit_entire_worktop_or_abort(who.account, None)
                .build();
            self.ledger
                .execute_manifest(manifest, vec![NonFungibleGlobalId::from_public_key(&who.pk)])
                .expect_commit_success();
            i += 1;
        }
        self.ledger.get_component_balance(who.account, XRD) - before
    }
}

fn assert_close(actual: Decimal, expected: Decimal) {
    let diff = if actual > expected { actual - expected } else { expected - actual };
    assert!(diff < dec!("0.000001"), "expected {} got {}", expected, actual);
}

#[test]
fn full_race_pays_3_2_1_after_fee() {
    let mut env = Env::new();
    let race = env.create_race(vec![1, 2, 3, 4, 5], T0 + 3600);

    let a = env.new_bettor();
    let b = env.new_bettor();
    let c = env.new_bettor();
    let d = env.new_bettor();
    env.bet(&a, race, 1, dec!(100)).expect_commit_success();
    env.bet(&b, race, 2, dec!(50)).expect_commit_success();
    env.bet(&c, race, 3, dec!(30)).expect_commit_success();
    env.bet(&d, race, 5, dec!(20)).expect_commit_success();

    env.set_time(T0 + 3700);
    env.submit_result(race, 1, 2, 3, vec![]).expect_commit_success();
    env.set_time(T0 + 3700 + 601);
    env.finalize(race).expect_commit_success();

    // pool 200, fee 10, prize 190, weighted total = 300 + 100 + 30 = 430
    let pa = env.claim_all(&a);
    let pb = env.claim_all(&b);
    let pc = env.claim_all(&c);
    let pd = env.claim_all(&d);
    assert_close(pa, dec!(100) * dec!(3) * dec!(190) / dec!(430));
    assert_close(pb, dec!(50) * dec!(2) * dec!(190) / dec!(430));
    assert_close(pc, dec!(30) * dec!(190) / dec!(430));
    assert_eq!(pd, Decimal::ZERO);
    assert!(pa + pb + pc <= dec!(190));

    // Owner can withdraw the 10 XRD fee.
    let badge = env.owner_badge;
    env.call_with_badge(badge, "withdraw_platform_fees", manifest_args!(XRD, dec!(10)))
        .expect_commit_success();
}

#[test]
fn cancelled_race_refunds_everyone() {
    let mut env = Env::new();
    let race = env.create_race(vec![1, 2, 3, 4], T0 + 3600);
    let a = env.new_bettor();
    let b = env.new_bettor();
    env.bet(&a, race, 1, dec!(40)).expect_commit_success();
    env.bet(&b, race, 4, dec!(25)).expect_commit_success();

    let badge = env.operator_badge;
    env.call_with_badge(badge, "cancel_race", manifest_args!(race)).expect_commit_success();

    assert_eq!(env.claim_all(&a), dec!(40));
    assert_eq!(env.claim_all(&b), dec!(25));
}

#[test]
fn cancel_during_dispute_window_refunds() {
    let mut env = Env::new();
    let race = env.create_race(vec![1, 2, 3, 4], T0 + 3600);
    let a = env.new_bettor();
    env.bet(&a, race, 2, dec!(10)).expect_commit_success();
    env.set_time(T0 + 3700);
    env.submit_result(race, 1, 2, 3, vec![]).expect_commit_success();

    let badge = env.operator_badge;
    env.call_with_badge(badge, "cancel_race", manifest_args!(race)).expect_commit_success();
    env.set_time(T0 + 5000);
    env.finalize(race).expect_commit_failure();
    assert_eq!(env.claim_all(&a), dec!(10));
}

#[test]
fn non_runner_is_refunded_and_excluded_from_prize() {
    let mut env = Env::new();
    let race = env.create_race(vec![1, 2, 3, 4, 5], T0 + 3600);
    let a = env.new_bettor();
    let nr = env.new_bettor();
    env.bet(&a, race, 1, dec!(100)).expect_commit_success();
    env.bet(&nr, race, 4, dec!(40)).expect_commit_success();

    env.set_time(T0 + 3700);
    env.submit_result(race, 1, 2, 3, vec![4]).expect_commit_success();
    env.set_time(T0 + 3700 + 601);
    env.finalize(race).expect_commit_success();

    // prize base = 140 - 40 = 100, fee 5, A gets 95
    assert_close(env.claim_all(&a), dec!(95));
    assert_eq!(env.claim_all(&nr), dec!(40));
}

#[test]
fn nobody_on_placed_horses_refunds_all_without_fee() {
    let mut env = Env::new();
    let race = env.create_race(vec![1, 2, 3, 4, 5], T0 + 3600);
    let a = env.new_bettor();
    let b = env.new_bettor();
    env.bet(&a, race, 4, dec!(30)).expect_commit_success();
    env.bet(&b, race, 5, dec!(20)).expect_commit_success();

    env.set_time(T0 + 3700);
    env.submit_result(race, 1, 2, 3, vec![]).expect_commit_success();
    env.set_time(T0 + 3700 + 601);
    env.finalize(race).expect_commit_success();

    assert_eq!(env.claim_all(&a), dec!(30));
    assert_eq!(env.claim_all(&b), dec!(20));
}

#[test]
fn guards_reject_bad_calls() {
    let mut env = Env::new();
    let race = env.create_race(vec![1, 2, 3, 4], T0 + 3600);
    let a = env.new_bettor();
    env.bet(&a, race, 1, dec!(10)).expect_commit_success();

    // invalid horse
    env.bet(&a, race, 9, dec!(10)).expect_commit_failure();
    // result before the race starts
    env.submit_result(race, 1, 2, 3, vec![]).expect_commit_failure();

    env.set_time(T0 + 3700);
    // betting after close
    env.bet(&a, race, 1, dec!(10)).expect_commit_failure();
    // duplicate placed horses
    env.submit_result(race, 1, 1, 2, vec![]).expect_commit_failure();
    // placed horse listed as non-runner
    env.submit_result(race, 1, 2, 3, vec![2]).expect_commit_failure();
    // oracle method without the oracle badge (operator badge instead)
    let op = env.operator_badge;
    env.call_with_badge(op, "submit_result", manifest_args!(race, 1u8, 2u8, 3u8, Vec::<u8>::new()))
        .expect_commit_failure();
    // claim before settlement
    let receipt_res = env.receipt;
    let component = env.component;
    let manifest = ManifestBuilder::new()
        .lock_fee_from_faucet()
        .withdraw_from_account(a.account, receipt_res, dec!(1))
        .take_all_from_worktop(receipt_res, "r")
        .call_method_with_name_lookup(component, "claim", |lookup| (lookup.bucket("r"),))
        .try_deposit_entire_worktop_or_abort(a.account, None)
        .build();
    env.ledger
        .execute_manifest(manifest, vec![NonFungibleGlobalId::from_public_key(&a.pk)])
        .expect_commit_failure();

    env.submit_result(race, 1, 2, 3, vec![]).expect_commit_success();
    // finalize inside dispute window
    env.finalize(race).expect_commit_failure();
    // operator cannot withdraw fees
    env.call_with_badge(op, "withdraw_platform_fees", manifest_args!(XRD, dec!(1)))
        .expect_commit_failure();
}

#[test]
fn create_race_validates_input() {
    let mut env = Env::new();
    let badge = env.operator_badge;
    env.call_with_badge(badge, "create_race", manifest_args!(Vec::<u8>::new(), T0 + 3600, XRD))
        .expect_commit_failure();
    env.call_with_badge(badge, "create_race", manifest_args!(vec![1u8, 1u8, 2u8], T0 + 3600, XRD))
        .expect_commit_failure();
    env.call_with_badge(badge, "create_race", manifest_args!(vec![1u8, 2u8], T0 - 10, XRD))
        .expect_commit_failure();
    // oracle badge cannot create races
    let oracle = env.oracle_badge;
    env.call_with_badge(oracle, "create_race", manifest_args!(vec![1u8, 2u8], T0 + 3600, XRD))
        .expect_commit_failure();
}
