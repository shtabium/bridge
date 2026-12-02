export { findComposer } from "../../bridge-ui/src/composer.js";
import { mountBridgeUI, type MountedUI } from "../../bridge-ui/src/index.js";
import {
  isSnapshot,
  isOperationResult,
  isBridgeEvent,
  isSummaryContentReply,
  isSupportReply,
  type SummaryContentRequest,
  type SummaryContentReply,
  type SupportRequest,
  type SupportReply,
  type BridgeClient,
  type BridgeEvent,
  type Context,
  type MutationEnvelope,
  type OperationResult,
  type Snapshot,
  sameContext,
} from "../../bridge-contracts/src/index.js";
export type Host = {
  generation: number;
  language?: NonNullable<BridgeClient["language"]>;
  nativeRouteAvailable?: boolean;
  invoke(request: MutationEnvelope): Promise<unknown>;
  snapshot(context: Context): Promise<unknown>;
  content?(request: SummaryContentRequest): Promise<unknown>;
  support?(request: SupportRequest): Promise<unknown>;
  subscribe?(listener: (event: BridgeEvent) => void): () => void;
  credential?(providerId: string, secret: string): Promise<unknown>;
};
export class HostBridgeClient implements BridgeClient {
  readonly developmentMode = false;
  readonly nativeRouteAvailable: boolean;
  readonly language: BridgeClient["language"];
  private current?: Snapshot;
  constructor(private host: Host) {
    this.language = host.language;
    this.nativeRouteAvailable = host.nativeRouteAvailable !== false;
  }
  private async summary(
    id: string,
    source: Context,
    operation: SummaryContentRequest["operation"],
  ): Promise<SummaryContentReply> {
    if (!this.current || !source.thread_id || !this.host.content)
      throw Error("SUMMARY_UNAVAILABLE");
    const result = await this.host.content({
      api_version: 1,
      context: this.current.context,
      expected_revision: this.current.revision,
      summary_id: id,
      source_thread_id: source.thread_id,
      operation,
    });
    if (
      !isSummaryContentReply(result) ||
      result.summary_id !== id ||
      result.version < 1 ||
      new TextEncoder().encode(result.text).length > 49152
    )
      throw Error("INVALID_SUMMARY");
    return result;
  }
  readSummaryPreview(id: string, source: Context) {
    return this.summary(id, source, { action: "read" });
  }
  editSummaryPreview(
    id: string,
    source: Context,
    version: number,
    text: string,
    operationId: string,
  ) {
    return this.summary(id, source, {
      action: "edit",
      operation_id: operationId,
      expected_version: version,
      text,
    });
  }
  async invoke(request: MutationEnvelope): Promise<OperationResult> {
    if (request.context.process_generation !== this.host.generation)
      throw Error("CONTEXT_CHANGED");
    let result: unknown;
    try {
      result = await this.host.invoke(request);
    } catch (error) {
      // The adapter positively rejected validation before accepting an operation.
      // No journal row exists to reconcile. Other failures remain uncertain.
      if ((error as { code?: string })?.code !== "REQUEST_NOT_ACCEPTED")
        throw error;
      return {
        api_version: 1,
        operation_id: request.operation_id,
        context: request.context,
        revision: request.expected_revision,
        state: "failed",
        error: {
          code: "INVALID_REQUEST",
          message:
            "Bridge rejected this request before it started. Refresh the current chat.",
          retryable: false,
          recovery: ["refresh_context"],
        },
        snapshot: null,
        preview: null,
        checkout_id: null,
        payment: null,
      };
    }
    if (!isOperationResult(result)) throw Error("INVALID_RESULT");
    if (result.snapshot) this.current = result.snapshot;
    return result;
  }
  async support(request: SupportRequest): Promise<SupportReply> {
    if (
      !this.current ||
      !this.host.support ||
      this.current.demo_mode ||
      !sameContext(this.current.context, request.context)
    )
      throw Error("SUPPORT_UNAVAILABLE");
    const result = await this.host.support(request);
    if (
      !isSupportReply(result) ||
      result.customer_id !== request.customer_id ||
      result.request_id !== request.request_id
    )
      throw Error("INVALID_SUPPORT_REPLY");
    return result;
  }
  async snapshot(context: Context): Promise<Snapshot> {
    if (context.process_generation !== this.host.generation)
      throw Error("CONTEXT_CHANGED");
    const result = await this.host.snapshot(context);
    if (!isSnapshot(result) || result.development_mode)
      throw Error("INVALID_SNAPSHOT");
    this.current = result;
    return result;
  }
  subscribe(listener: (event: BridgeEvent) => void) {
    return (
      this.host.subscribe?.((event) => {
        if (isBridgeEvent(event)) listener(event);
      }) ?? (() => {})
    );
  }
  dispose() {}
  async storeByokCredential(providerId: string, secret: string): Promise<void> {
    if (!this.host.credential)
      throw Error("SECURE_CREDENTIAL_CHANNEL_UNAVAILABLE");
    await this.host.credential(providerId, secret);
  }
}
const mounts = new WeakMap<Element, MountedUI>();
export function mount(options: {
  anchor: Element;
  client: BridgeClient;
  context: Context;
  quotaAnchor?: Element;
}): MountedUI {
  mounts.get(options.anchor)?.dispose();
  const ui = mountBridgeUI(
    options.anchor,
    options.client,
    options.context,
    options.quotaAnchor,
  );
  mounts.set(options.anchor, ui);
  return ui;
}
export function mountHost(options: {
  anchor: Element;
  context: Context;
  host: Host;
  quotaAnchor?: Element;
}) {
  return mount({
    ...options,
    client: new HostBridgeClient(options.host),
  });
}
