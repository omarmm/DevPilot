import { describe, expect, it } from "vitest";
import { AppError, getBackend, setBackend } from "../lib/ipc";

describe("backend resolution", () => {
  it("concurrent first calls share one backend instance", async () => {
    setBackend(null);
    const [a, b] = await Promise.all([getBackend(), getBackend()]);
    expect(a).toBe(b);
    expect(a.native).toBe(false);
  });
  it("does not expose package installation in read-only discovery", async () => {
    setBackend(null);
    const backend = await getBackend();
    await expect(backend.invoke("environment_install", { packages: ["git"], upgrade: false }))
      .rejects.toMatchObject({ code: "unsupported" });
  });

});

describe("AppError.from", () => {
  it("keeps structured backend errors", () => {
    const e = AppError.from({ code: "permissionDenied", message: "Denied", hint: "Try again", detail: null });
    expect(e).toBeInstanceOf(AppError);
    expect(e.code).toBe("permissionDenied");
    expect(e.hint).toBe("Try again");
  });
  it("wraps unknown values", () => {
    expect(AppError.from("boom").message).toBe("boom");
    expect(AppError.from(new Error("bad")).code).toBe("io");
  });
});
