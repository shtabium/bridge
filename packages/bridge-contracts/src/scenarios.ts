import { mockSnapshot, MOCK_CONTEXT } from "./mock.js";
import type {
  ErrorCode,
  OperationResult,
  Snapshot,
  PaymentState,
  AccountState,
} from "./generated.js";
export type ScenarioFixture = {
  id: string;
  synthetic: true;
  snapshot: Snapshot;
  result: OperationResult | null;
};
const errors: ErrorCode[] = [
  "UNSUPPORTED_BUILD",
  "CONTEXT_CHANGED",
  "TURN_BUSY",
  "AUTH_REQUIRED",
  "HISTORY_INCOMPATIBLE",
  "POLICY_EXPIRED",
  "INSUFFICIENT_BALANCE",
  "UPSTREAM_UNAVAILABLE",
  "OPERATION_INDETERMINATE",
  "CONFIG_CONFLICT",
];
export const scenarios: ScenarioFixture[] = [
  {
    id: "native-unknown-build",
    synthetic: true,
    snapshot: mockSnapshot(),
    result: null,
  },
  ...errors.map((code) => ({
    id: code.toLowerCase(),
    synthetic: true as const,
    snapshot: mockSnapshot(),
    result: {
      api_version: 1,
      operation_id: "scenario-" + code.toLowerCase(),
      context: MOCK_CONTEXT,
      revision: 0,
      state:
        code === "OPERATION_INDETERMINATE"
          ? ("indeterminate" as const)
          : ("failed" as const),
      error: {
        code,
        message: "Synthetic development scenario",
        retryable: false,
        recovery: ["offer_summary" as const],
      },
      snapshot: null,
      preview: null,
      checkout_id: null,
      payment: null,
    },
  })),
  ...(
    [
      "signed_out",
      "expired",
      "revoked",
      "provisioning",
      "access_pending",
    ] as AccountState[]
  ).map((account) => ({
    id: "account-" + account,
    synthetic: true as const,
    snapshot: { ...mockSnapshot(), account },
    result: null,
  })),
  ...(
    [
      "received_credit_pending",
      "credited_access_pending",
      "expired",
      "failed",
    ] as PaymentState[]
  ).map((payment) => ({
    id: "payment-" + payment,
    synthetic: true as const,
    snapshot: mockSnapshot(),
    result: {
      api_version: 1,
      operation_id: "scenario-payment-" + payment,
      context: MOCK_CONTEXT,
      revision: 0,
      state: "committed" as const,
      error: null,
      snapshot: null,
      preview: null,
      checkout_id: "synthetic-order",
      payment,
    },
  })),
  ...(
    [
      "active_turn",
      "unresolved_approval",
      "executing_tool",
      "inflight_request",
    ] as const
  ).map((key) => ({
    id: "boundary-" + key,
    synthetic: true as const,
    snapshot: {
      ...mockSnapshot(),
      boundary: { ...mockSnapshot().boundary, [key]: true },
    },
    result: null,
  })),
];
