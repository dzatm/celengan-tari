// Engine tests for Celengan (tari_template_test_tooling).
//
// These mirror web/engine.test.mjs case-for-case against the real Tari
// engine. Written against the API documented at
// https://ootle.tari.com/guides/testing-templates/ — NOT YET RUN: the build
// environment for this entry has no Rust toolchain, so `cargo test` has not
// been executed here. The executed verification for this entry is the node
// test suite (web/engine.test.mjs, 11 passing), which exercises the same
// rules in the web engine that the demo runs. Run these with: cargo test
//
// Amounts are exact µT (1 XTM = 1_000_000 µT). Goal used below: 1 XTM.

use tari_template_lib::prelude::*;
use tari_template_lib::types::{VirtualSubstate, VirtualSubstateId};
use tari_template_test_tooling::{assert_reject_reason, transaction::args, TemplateTest};

const GOAL: u64 = 1_000_000; // 1 XTM in µT
const DEADLINE_EPOCH: u64 = 10;

/// Creates a funded owner account and a Celengan component
/// (goal = GOAL µT, deadline = epoch 10), returning everything tests need.
fn setup() -> (
    TemplateTest,
    ComponentAddress, // owner account
    tari_template_lib::types::crypto::RistrettoSecretKey,
    ComponentAddress, // celengan component
) {
    let mut test = TemplateTest::my_crate();
    let template = test.get_template_address("Celengan");
    let (owner, _owner_proof, owner_key) = test.create_funded_account();

    test.execute_expect_success(
        test.transaction()
            .allocate_component_address("celengan")
            .call_function(
                template,
                "new",
                args![
                    Workspace("celengan"),
                    Amount::from(GOAL),
                    DEADLINE_EPOCH,
                    "test vault".to_string()
                ],
            )
            .build_and_seal(&owner_key),
        vec![],
    );

    let (celengan, _) = test
        .read_only_state_store()
        .get_components_by_template_address(template)
        .unwrap()
        .remove(0);

    (test, owner, owner_key, celengan)
}

fn celengan_balance(test: &TemplateTest, celengan: ComponentAddress) -> Amount {
    let vaults = test
        .read_only_state_store()
        .get_vaults_for_component(celengan)
        .unwrap();
    vaults.values().next().expect("celengan holds a vault").balance()
}

/// Withdraws `amount` µT from `account` and deposits it into the vault.
fn deposit(
    test: &mut TemplateTest,
    account: ComponentAddress,
    account_key: &tari_template_lib::types::crypto::RistrettoSecretKey,
    celengan: ComponentAddress,
    amount: u64,
) {
    test.execute_expect_success(
        test.transaction()
            .call_method(account, "withdraw", args![TARI_TOKEN, amount])
            .put_last_instruction_output_on_workspace("bucket")
            .call_method(celengan, "deposit", args![Workspace("bucket")])
            .build_and_seal(account_key),
        vec![],
    );
}

#[test]
fn case1_create_and_partial_deposit_progress_is_exact() {
    let (mut test, owner, owner_key, celengan) = setup();

    deposit(&mut test, owner, &owner_key, celengan, 250_000);
    assert_eq!(celengan_balance(&test, celengan), Amount::from(250_000u64));

    let (deposited, goal, percent_bps, epochs_left): (Amount, Amount, u64, u64) = test
        .call_method(celengan, "progress", args![], vec![])
        .unwrap();
    assert_eq!(deposited, Amount::from(250_000u64));
    assert_eq!(goal, Amount::from(GOAL));
    assert_eq!(percent_bps, 2500);
    assert_eq!(epochs_left, DEADLINE_EPOCH);
}

#[test]
fn case2_early_withdraw_is_refused() {
    let (mut test, owner, owner_key, celengan) = setup();
    deposit(&mut test, owner, &owner_key, celengan, 400_000);

    let reason = test.execute_expect_failure(
        test.transaction()
            .call_method(celengan, "withdraw", args![])
            .put_last_instruction_output_on_workspace("payout")
            .call_method(owner, "deposit", args![Workspace("payout")])
            .build_and_seal(&owner_key),
        vec![],
    );
    assert_reject_reason(reason, "withdraw refused: goal not reached");

    // A refused withdraw must not move any funds.
    assert_eq!(celengan_balance(&test, celengan), Amount::from(400_000u64));
}

#[test]
fn case3_deposit_to_exactly_goal_then_withdraw_succeeds() {
    let (mut test, owner, owner_key, celengan) = setup();
    deposit(&mut test, owner, &owner_key, celengan, 600_000);
    deposit(&mut test, owner, &owner_key, celengan, 400_000); // exactly GOAL

    test.execute_expect_success(
        test.transaction()
            .call_method(celengan, "withdraw", args![])
            .put_last_instruction_output_on_workspace("payout")
            .call_method(owner, "deposit", args![Workspace("payout")])
            .build_and_seal(&owner_key),
        vec![],
    );

    assert_eq!(celengan_balance(&test, celengan), Amount::from(0u64));
}

#[test]
fn case4_deadline_passes_with_goal_unmet_then_withdraw_succeeds() {
    let (mut test, owner, owner_key, celengan) = setup();
    deposit(&mut test, owner, &owner_key, celengan, 300_000);

    // Advance consensus to the deadline epoch; the template reads it via
    // Consensus::current_epoch().
    test.set_virtual_substate(
        VirtualSubstateId::CurrentEpoch,
        VirtualSubstate::CurrentEpoch(DEADLINE_EPOCH),
    );

    test.execute_expect_success(
        test.transaction()
            .call_method(celengan, "withdraw", args![])
            .put_last_instruction_output_on_workspace("payout")
            .call_method(owner, "deposit", args![Workspace("payout")])
            .build_and_seal(&owner_key),
        vec![],
    );

    assert_eq!(celengan_balance(&test, celengan), Amount::from(0u64));
}

#[test]
fn case5_non_owner_withdraw_is_refused() {
    let (mut test, owner, owner_key, celengan) = setup();
    deposit(&mut test, owner, &owner_key, celengan, GOAL); // unlocked

    let (stranger, _stranger_proof, stranger_key) = test.create_funded_account();

    // `withdraw` is not opened in the component access rules, so only the
    // component creator (owner) can call it; the stranger's call is denied
    // by the engine before the method body runs.
    test.execute_expect_failure(
        test.transaction()
            .call_method(celengan, "withdraw", args![])
            .put_last_instruction_output_on_workspace("payout")
            .call_method(stranger, "deposit", args![Workspace("payout")])
            .build_and_seal(&stranger_key),
        vec![],
    );

    assert_eq!(celengan_balance(&test, celengan), Amount::from(GOAL));

    // ...but anyone may deposit.
    deposit(&mut test, stranger, &stranger_key, celengan, 50_000);
    assert_eq!(
        celengan_balance(&test, celengan),
        Amount::from(GOAL + 50_000)
    );
}

#[test]
fn case6_zero_goal_and_zero_deposit_are_rejected() {
    let mut test = TemplateTest::my_crate();
    let template = test.get_template_address("Celengan");
    let (owner, _owner_proof, owner_key) = test.create_funded_account();

    // Zero goal at create.
    let reason = test.execute_expect_failure(
        test.transaction()
            .allocate_component_address("bad_vault")
            .call_function(
                template,
                "new",
                args![
                    Workspace("bad_vault"),
                    Amount::from(0u64),
                    DEADLINE_EPOCH,
                    "bad".to_string()
                ],
            )
            .build_and_seal(&owner_key),
        vec![],
    );
    assert_reject_reason(reason, "goal must be a positive amount");

    // Deadline not in the future (harness epoch is 0, deadline 0).
    let reason = test.execute_expect_failure(
        test.transaction()
            .allocate_component_address("bad_vault2")
            .call_function(
                template,
                "new",
                args![
                    Workspace("bad_vault2"),
                    Amount::from(GOAL),
                    0u64,
                    "bad".to_string()
                ],
            )
            .build_and_seal(&owner_key),
        vec![],
    );
    assert_reject_reason(reason, "deadline epoch must be in the future");

    // Zero-amount deposit into a valid vault.
    let (mut test, owner, owner_key, celengan) = setup();
    let reason = test.execute_expect_failure(
        test.transaction()
            .call_method(owner, "withdraw", args![TARI_TOKEN, 0u64])
            .put_last_instruction_output_on_workspace("bucket")
            .call_method(celengan, "deposit", args![Workspace("bucket")])
            .build_and_seal(&owner_key),
        vec![],
    );
    assert_reject_reason(reason, "deposit amount must be a positive amount");
    assert_eq!(celengan_balance(&test, celengan), Amount::from(0u64));
}

#[test]
fn case7_multiple_deposits_accumulate_exactly() {
    let (mut test, owner, owner_key, celengan) = setup();

    // 0.1 + 0.2 XTM in µT — the float trap, exact in integers.
    deposit(&mut test, owner, &owner_key, celengan, 100_000);
    deposit(&mut test, owner, &owner_key, celengan, 200_000);
    assert_eq!(celengan_balance(&test, celengan), Amount::from(300_000u64));

    for _ in 0..7 {
        deposit(&mut test, owner, &owner_key, celengan, 100_000);
    }
    assert_eq!(celengan_balance(&test, celengan), Amount::from(GOAL));
}
