//! Celengan — a Tari Ootle savings-goal vault.
//!
//! A personal "piggy bank" component: set a goal in XTM and a self-imposed
//! deadline epoch, deposit toward the goal, and withdraw only once the goal
//! is reached — or after the deadline passes. Early withdrawal is refused
//! by the template itself; that refusal is the product.
//!
//! Rules (all amounts are exact integer microTari, 1 XTM = 1_000_000 µT):
//! 1. `new(goal, deadline_epoch, label)` opens a vault. Goal must be > 0 µT
//!    and the deadline epoch must be in the future.
//! 2. `deposit(bucket)` adds funds to the vault. Anyone may deposit.
//! 3. `withdraw()` is owner-only (component access rules: the method is not
//!    opened, so only the component creator can call it) and succeeds ONLY
//!    when the goal is reached OR the current epoch >= the deadline.
//!    Otherwise it panics with a refusal message and the transaction fails.
//! 4. `progress()` is read-only: (deposited, goal, percent_bps, epochs_left).
//! 5. Vault balance can never go negative; deposits/withdrawals are exact µT.
//!
//! Events: celengan.created, celengan.deposited, celengan.goal_reached,
//! celengan.withdrawn. Payloads carry stringified µT amounts.
//!
//! The web demo in `web/` implements these exact rules in the browser
//! (integer µT math, same refusal wording) and is covered by node tests in
//! `web/engine.test.mjs`; `tests/celengan.rs` mirrors those cases against
//! the real engine via tari_template_test_tooling.

use tari_template_lib::prelude::*;

#[template]
mod celengan {
    use super::*;

    pub struct Celengan {
        vault: Vault,
        goal: Amount,
        deadline_epoch: u64,
        label: String,
    }

    impl Celengan {
        /// Creates a new savings-goal vault holding the native TARI token.
        ///
        /// `goal` is in µT (1 XTM = 1_000_000 µT). `deadline_epoch` is the
        /// epoch at which the vault unlocks even if the goal was not met;
        /// epochs advance with Tari L1 blocks (~20 minutes each) and are
        /// read from consensus, never from a client-supplied clock.
        pub fn new(
            alloc: ComponentAddressAllocation,
            goal: Amount,
            deadline_epoch: u64,
            label: String,
        ) -> Component<Self> {
            assert!(
                goal != Amount::from(0u64),
                "goal must be a positive amount of µT"
            );
            assert!(
                deadline_epoch > Consensus::current_epoch(),
                "deadline epoch must be in the future"
            );

            let component = Self {
                vault: Vault::new_empty(TARI_TOKEN),
                goal,
                deadline_epoch,
                label,
            };

            emit(
                "celengan.created",
                Metadata::from_iter([
                    ("goal", component.goal.to_string()),
                    ("deadline_epoch", component.deadline_epoch.to_string()),
                    ("label", component.label.clone()),
                ]),
            );

            // deposit/progress are open to anyone; withdraw stays on the
            // default creator-only rule, which is what makes it owner-only.
            let access_rules = ComponentAccessRules::new()
                .method("deposit", rule![allow_all])
                .method("progress", rule![allow_all])
                .method("balance", rule![allow_all])
                .method("label", rule![allow_all]);

            Component::new(component)
                .with_access_rules(access_rules)
                .with_address_allocation(alloc)
                .create()
        }

        /// Deposits a bucket of TARI into the vault. Anyone may deposit.
        pub fn deposit(&mut self, bucket: Bucket) {
            let amount = bucket.amount();
            assert!(
                amount != Amount::from(0u64),
                "deposit amount must be a positive amount of µT"
            );

            let before = self.vault.balance();
            self.vault.deposit(bucket);
            let after = self.vault.balance();

            emit(
                "celengan.deposited",
                Metadata::from_iter([
                    ("amount", amount.to_string()),
                    ("balance", after.to_string()),
                ]),
            );

            if before < self.goal && after >= self.goal {
                emit(
                    "celengan.goal_reached",
                    Metadata::from_iter([
                        ("goal", self.goal.to_string()),
                        ("balance", after.to_string()),
                    ]),
                );
            }
        }

        /// Withdraws the full vault balance to the owner.
        ///
        /// Owner-only via component access rules (see `new`). Succeeds only
        /// when the goal is reached or the deadline epoch has been reached;
        /// otherwise the transaction is refused with a clear message and no
        /// funds move.
        pub fn withdraw(&mut self) -> Bucket {
            let balance = self.vault.balance();
            let goal_reached = balance >= self.goal;
            let current_epoch = Consensus::current_epoch();
            let deadline_passed = current_epoch >= self.deadline_epoch;

            assert!(
                goal_reached || deadline_passed,
                "withdraw refused: goal not reached ({} µT of {} µT) and deadline epoch {} not reached (current epoch {}) — the vault unlocks when the goal is reached or the deadline passes",
                balance,
                self.goal,
                self.deadline_epoch,
                current_epoch
            );
            assert!(
                balance != Amount::from(0u64),
                "withdraw refused: the vault is empty"
            );

            let bucket = self.vault.withdraw(balance);

            emit(
                "celengan.withdrawn",
                Metadata::from_iter([
                    ("amount", balance.to_string()),
                    (
                        "reason",
                        if goal_reached {
                            "goal_reached".to_string()
                        } else {
                            "deadline_passed".to_string()
                        },
                    ),
                ]),
            );

            bucket
        }

        /// Read-only progress: (deposited, goal, percent_bps, epochs_left).
        /// Percent is exact integer basis points (10000 = 100.00%).
        pub fn progress(&self) -> (Amount, Amount, u64, u64) {
            let deposited = self.vault.balance();
            let percent_bps: u64 = ((deposited * Amount::from(10_000u64)) / self.goal).to_u64();
            let epochs_left = self
                .deadline_epoch
                .saturating_sub(Consensus::current_epoch());
            (deposited, self.goal, percent_bps, epochs_left)
        }

        /// Current vault balance in µT.
        pub fn balance(&self) -> Amount {
            self.vault.balance()
        }

        /// The vault's label.
        pub fn label(&self) -> String {
            self.label.clone()
        }
    }

    /// Emits a Celengan event with a stringified-µT payload so indexers and
    /// clients can parse amounts without knowing the template ABI.
    fn emit(topic: &str, payload: Metadata) {
        emit_event!(topic, payload);
    }
}
