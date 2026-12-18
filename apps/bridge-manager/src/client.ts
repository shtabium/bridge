import {
  t,
  bindText,
  withText,
  bindAttribute,
  bindProperty,
  bindMarkup,
} from "../../../packages/bridge-i18n/src/index.js";
import { ManagerMessageError } from "./manager-error.js";
export type ManagerResponse = {
  request_id: string;
  ok: boolean;
  data: unknown;
  error: string | null;
};
export interface ManagerTransport {
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
}
export class ManagerClient {
  private busy = false;
  private idle: Promise<void> = Promise.resolve();
  waitUntilIdle() {
    return this.idle;
  }
  constructor(
    private transport: ManagerTransport,
    public development = false,
  ) {}
  private async exclusive<T>(operation: () => Promise<T>): Promise<T> {
    if (this.busy) throw new ManagerMessageError(() => t("operation.busy"));
    this.busy = true;
    let release!: () => void;
    this.idle = new Promise<void>((resolve) => {
      release = resolve;
    });
    try {
      return await operation();
    } finally {
      this.busy = false;
      release();
    }
  }
  request(action: Record<string, unknown>): Promise<ManagerResponse> {
    return this.exclusive(() =>
      this.transport.invoke("control", {
        action,
        development: this.development,
      }),
    );
  }
  launch(options?: Record<string, unknown>, launchId?: string) {
    if (this.development)
      return Promise.reject(
        new ManagerMessageError(() =>
          t("message.managed.launch.requires.real.local.control"),
        ),
      );
    return this.exclusive(() =>
      this.transport.invoke(
        "managed_startup",
        launchId ? { options, launchId } : options ? { options } : undefined,
      ),
    );
  }
  start() {
    return this.exclusive(() =>
      this.transport.invoke("start_helper", {
        development: this.development,
      }),
    );
  }
  async saveCredential(
    input: HTMLInputElement,
    provider: "managed" = "managed",
  ) {
    const secret = input.value;
    input.value = "";
    if (this.development)
      throw new ManagerMessageError(() =>
        t(
          "message.real.credentials.cannot.be.stored.through.the.commerce.preview",
        ),
      );
    try {
      return await this.exclusive(() =>
        this.transport.invoke("store_developer_credential", {
          secret,
          provider,
        }),
      );
    } finally {
      input.value = "";
    }
  }
}
