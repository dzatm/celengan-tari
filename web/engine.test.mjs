// Node tests for the Celengan engine (web/engine.mjs).
// Mirrors tests/celengan.rs case-for-case; run with: node --test web/engine.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

import {
  CelenganVault,
  CelenganError,
  parseXtmToMicro,
  formatMicro,
  formatPercentBps,
} from "./engine.mjs";

const OWNER = "owner";
const STRANGER = "stranger";
const XTM = 1_000_000n;

function makeVault(overrides = {}) {
  return new CelenganVault({
    owner: OWNER,
    goalMicro: 100n * XTM,
    deadlineEpoch: 10,
    label: "test vault",
    currentEpoch: 0,
    ...overrides,
  });
}

test("parse/format XTM <-> µT is exact", () => {
  assert.equal(parseXtmToMicro("0"), 0n);
  assert.equal(parseXtmToMicro("1"), 1_000_000n);
  assert.equal(parseXtmToMicro("1.5"), 1_500_000n);
  assert.equal(parseXtmToMicro("0.000001"), 1n);
  assert.equal(parseXtmToMicro("123.456789"), 123_456_789n);
  assert.equal(parseXtmToMicro(" 2.25 "), 2_250_000n);

  assert.equal(formatMicro(0n), "0");
  assert.equal(formatMicro(1_500_000n), "1.5");
  assert.equal(formatMicro(1n), "0.000001");
  assert.equal(formatMicro(123_456_789n), "123.456789");
  assert.equal(formatMicro(100_000_000n), "100");

  for (const bad of ["", "abc", "-1", "1.0000001", "1,5", "1e3", ".5", "1."]) {
    assert.throws(() => parseXtmToMicro(bad), CelenganError, `should reject "${bad}"`);
  }
});

test("case 1: create + partial deposit -> progress reports exact µT and percent", () => {
  const vault = makeVault();
  vault.deposit(25n * XTM);

  const p = vault.progress();
  assert.equal(p.depositedMicro, 25_000_000n);
  assert.equal(p.goalMicro, 100_000_000n);
  assert.equal(p.percentBps, 2500n);
  assert.equal(p.percent, "25.00%");
  assert.equal(p.epochsRemaining, 10);
  assert.equal(p.goalReached, false);
  assert.equal(p.unlocked, false);

  const types = vault.events.map((e) => e.type);
  assert.deepEqual(types, ["celengan.created", "celengan.deposited"]);
});

test("case 2: early withdraw before goal AND before deadline -> refused", () => {
  const vault = makeVault();
  vault.deposit(40n * XTM);

  assert.throws(
    () => vault.withdraw(OWNER),
    (err) =>
      err instanceof CelenganError &&
      /withdraw refused: goal not reached/.test(err.message) &&
      /deadline epoch 10 not reached/.test(err.message),
  );
  // A refused withdraw must not move any funds.
  assert.equal(vault.balanceMicro, 40n * XTM);
  assert.equal(vault.events.some((e) => e.type === "celengan.withdrawn"), false);
});

test("case 3: deposit to exactly goal -> withdraw succeeds, vault empties, goal_reached emitted", () => {
  const vault = makeVault();
  vault.deposit(60n * XTM);
  vault.deposit(40n * XTM); // exactly 100 XTM total

  const goalEvents = vault.events.filter((e) => e.type === "celengan.goal_reached");
  assert.equal(goalEvents.length, 1);
  assert.equal(vault.progress().goalReached, true);
  assert.equal(vault.progress().percent, "100.00%");

  const payout = vault.withdraw(OWNER);
  assert.equal(payout, 100n * XTM);
  assert.equal(vault.balanceMicro, 0n);

  const withdrawn = vault.events.find((e) => e.type === "celengan.withdrawn");
  assert.equal(withdrawn.amountMicro, 100n * XTM);
  assert.equal(withdrawn.reason, "goal_reached");
});

test("case 4: deadline passes with goal unmet -> withdraw succeeds", () => {
  const vault = makeVault();
  vault.deposit(30n * XTM);

  vault.advanceEpoch(10); // current epoch 10 == deadline epoch 10
  const p = vault.progress();
  assert.equal(p.deadlinePassed, true);
  assert.equal(p.goalReached, false);
  assert.equal(p.unlocked, true);
  assert.equal(p.epochsRemaining, 0);

  const payout = vault.withdraw(OWNER);
  assert.equal(payout, 30n * XTM);
  assert.equal(vault.balanceMicro, 0n);
  const withdrawn = vault.events.find((e) => e.type === "celengan.withdrawn");
  assert.equal(withdrawn.reason, "deadline_passed");
});

test("case 5: non-owner withdraw -> refused (even when unlocked)", () => {
  const vault = makeVault();
  vault.deposit(100n * XTM); // goal reached, vault unlocked

  assert.throws(
    () => vault.withdraw(STRANGER),
    (err) => err instanceof CelenganError && /only the vault owner can withdraw/.test(err.message),
  );
  assert.equal(vault.balanceMicro, 100n * XTM);

  // ...but anyone may deposit.
  vault.deposit(5n * XTM, STRANGER);
  assert.equal(vault.balanceMicro, 105n * XTM);
});

test("case 6: zero/negative amounts and zero goal -> rejected at create/deposit", () => {
  assert.throws(() => makeVault({ goalMicro: 0n }), /goal must be a positive amount/);
  assert.throws(() => makeVault({ goalMicro: -1n }), /goal must be a positive amount/);
  assert.throws(() => makeVault({ deadlineEpoch: 0 }), /deadline epoch must be in the future/);
  assert.throws(
    () => makeVault({ currentEpoch: 5, deadlineEpoch: 5 }),
    /deadline epoch must be in the future/,
  );

  const vault = makeVault();
  assert.throws(() => vault.deposit(0n), /deposit amount must be a positive amount/);
  assert.throws(() => vault.deposit(-5n), /deposit amount must be a positive amount/);
  assert.throws(() => vault.deposit(1.5), /deposit amount must be a positive amount/);
  assert.equal(vault.balanceMicro, 0n);
});

test("case 7: multiple deposits accumulate exactly (no float anywhere)", () => {
  const vault = makeVault({ goalMicro: 1n * XTM, deadlineEpoch: 100 });
  // The classic float trap: 0.1 + 0.2 !== 0.3 in IEEE754. In µT it is exact.
  vault.deposit(parseXtmToMicro("0.1"));
  vault.deposit(parseXtmToMicro("0.2"));
  assert.equal(vault.balanceMicro, 300_000n);
  assert.equal(formatMicro(vault.balanceMicro), "0.3");

  for (let i = 0; i < 7; i++) vault.deposit(parseXtmToMicro("0.1"));
  assert.equal(vault.balanceMicro, 1_000_000n);
  assert.equal(vault.progress().percent, "100.00%");
});

test("extra: goal_reached fires once per crossing, not on later deposits", () => {
  const vault = makeVault({ goalMicro: 10n * XTM });
  vault.deposit(10n * XTM);
  vault.deposit(10n * XTM);
  vault.deposit(10n * XTM);
  assert.equal(vault.events.filter((e) => e.type === "celengan.goal_reached").length, 1);
  assert.equal(vault.progress().percent, "300.00%");
});

test("extra: withdraw from an empty (but unlocked) vault -> refused", () => {
  const vault = makeVault();
  vault.advanceEpoch(10); // unlocked via deadline, balance still 0
  assert.throws(() => vault.withdraw(OWNER), /the vault is empty/);
});

test("extra: percent formatting is exact basis-point math", () => {
  assert.equal(formatPercentBps(0n), "0.00%");
  assert.equal(formatPercentBps(1n), "0.01%");
  assert.equal(formatPercentBps(3333n), "33.33%");
  assert.equal(formatPercentBps(10000n), "100.00%");

  const vault = makeVault({ goalMicro: 3n * XTM });
  vault.deposit(1n * XTM);
  // 1/3 in basis points truncates to 3333 bps — exact integer division, no float.
  assert.equal(vault.progress().percentBps, 3333n);
  assert.equal(vault.progress().percent, "33.33%");
});
