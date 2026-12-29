import { localPayload, localSummary, looksLikeJwt, payloadView } from "./jwt";
import { ClusterTooLarge } from "@/transport/transport";

function token(payload: string, header = '{"alg":"none"}') {
  return [header, payload].map((value) =>
    btoa(value).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "")).join(".") + ".";
}

it("preserves duplicate names, numeric keys and exact values for selected files and owner payloads", () => {
  const raw = '{"sub":"first","3":9007199254740993,"sub":"last","data":{"b":[{},9007199254740993],"a":"\\",\\""}}';
  const claims = [
    { name: "sub", value: "first" }, { name: "3", value: "9007199254740993" }, { name: "sub", value: "last" },
    { name: "data", value: '{"a":"\\",\\"","b":[{},9007199254740993]}' },
  ];
  const payload = localPayload(token(raw));
  expect(payload.claims).toEqual(claims);
  expect(payload.formattedJson).toContain('"3": 9007199254740993');
  expect(payloadView({ claims: claims.map(({ name }) => ({ name, value: null, title: null, help: null })),
    formattedJson: raw }).claims).toEqual(claims);
});

it("checks file size before decoding and uses the last timestamp with whole seconds", () => {
  const input = token('{"exp":1,"exp":2000.9,"iat":"bad"}');
  expect(looksLikeJwt(input)).toBe(true);
  expect(localSummary(input, 1700)).toEqual({
    status: "expires-soon", header: { alg: "none", typ: null, kid: null },
    times: { exp: { kind: "at", value: "1970-01-01 00:33:20 UTC" }, nbf: { kind: "absent" }, iat: { kind: "unreadable" } },
  });
  expect(localSummary(input.padEnd(65536), 2001).status).toBe("expired");
  expect(() => localSummary(input.padEnd(65537))).toThrow(ClusterTooLarge);
  expect(looksLikeJwt("opaque")).toBe(false);
  expect(looksLikeJwt(token("{}", "{}"))).toBe(false);
});

it("refuses malformed or deeply nested input before showing a summary", () => {
  for (const raw of ["null", "[]", '{"broken":', '{"a":1e400}', '{"a":"\\ud800"}',
    '{"x":' + "[".repeat(128) + "]".repeat(128) + "}"]) {
    expect(() => localSummary(token(raw))).toThrow();
    expect(() => localSummary(token("{}", raw))).toThrow();
    expect(() => localPayload(token(raw))).toThrow();
  }
});
