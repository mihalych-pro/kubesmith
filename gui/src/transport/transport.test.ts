import { isAppError, TransportError } from "@/transport/transport";

describe("isAppError", () => {
  it.each(["not-found", "invalid-input", "io", "internal"])("accepts the kind %s", (kind) => {
    expect(isAppError({ kind, message: "text" })).toBe(true);
  });

  it.each([
    ["null", null],
    ["a string", "not-found"],
    ["an Error", new Error("text")],
    ["an object without message", { kind: "io" }],
    ["an object without kind", { message: "text" }],
    ["a message that is not a string", { kind: "io", message: 42 }],
    ["an unknown kind", { kind: "timeout", message: "text" }],
    ["a kind that is a key of Object.prototype", { kind: "toString", message: "text" }],
  ])("rejects %s", (_name, value) => {
    expect(isAppError(value)).toBe(false);
  });
});

describe("TransportError", () => {
  it("keeps the AppError and uses its message", () => {
    const error = new TransportError({ kind: "not-found", message: "no such file" });

    expect(error).toBeInstanceOf(Error);
    expect(error.name).toBe("TransportError");
    expect(error.message).toBe("no such file");
    expect(error.error).toEqual({ kind: "not-found", message: "no such file" });
  });
});
