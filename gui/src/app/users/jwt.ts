import type { UserJwtPayloadDto } from "@bindings/UserJwtPayloadDto";
import type { UserJwtSummaryDto } from "@bindings/UserJwtSummaryDto";
import type { UserTimeClaimDto } from "@bindings/UserTimeClaimDto";
import type { JwtPayload, JwtSummary } from "./JwtInspector";
import { ClusterTooLarge } from "@/transport/transport";

export function utc(seconds: string) {
  const date = new Date(Number(seconds) * 1000);
  return Number.isNaN(date.valueOf()) ? seconds : date.toISOString().replace("T", " ").replace(".000Z", " UTC");
}

export function summaryView({ alg, typ, kid, status, expires, notBefore, issuedAt }: UserJwtSummaryDto): JwtSummary {
  const time = (item: UserTimeClaimDto) => item.kind === "at" ? { kind: item.kind, value: utc(item.seconds) } : item;
  return { header: { alg, typ, kid }, status, times: { exp: time(expires), nbf: time(notBefore), iat: time(issuedAt) } };
}

export function payloadView({ claims, formattedJson }: UserJwtPayloadDto): JwtPayload {
  const members = readObject(formattedJson).claims;
  requireValid(claims.length === members.length && claims.every(({ name }, i) => name === members[i].name));
  return { claims: members, formattedJson };
}

function requireValid(value: unknown): asserts value {
  if (!value) throw new Error();
}

function decode(part: string) {
  requireValid(/^[A-Za-z0-9_-]*={0,2}$/.test(part));
  const decoded = atob(part.replaceAll("-", "+").replaceAll("_", "/"));
  return Uint8Array.from(decoded, (character) => character.charCodeAt(0));
}

function object(part: string) {
  return readObject(new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(decode(part)));
}

function split(token: string) {
  if (new TextEncoder().encode(token).length > 65536) throw new ClusterTooLarge();
  const parts = token.trim().split(".");
  requireValid(parts.length === 3);
  decode(parts[2]);
  return parts;
}

export function looksLikeJwt(token: string) {
  try {
    const [header, payload] = split(token);
    decode(payload);
    return typeof object(header).data.alg === "string";
  } catch {
    return false;
  }
}

function time(value: unknown): UserTimeClaimDto {
  if (value === undefined) return { kind: "absent" };
  return typeof value === "number" && Math.abs(value) < 2 ** 62
    ? { kind: "at", seconds: BigInt(Math.trunc(value)).toString() } : { kind: "unreadable" };
}

export function localSummary(token: string, now = Math.floor(Date.now() / 1000)) {
  const [header, payload] = split(token);
  const fields = object(header).data;
  const data = object(payload).data;
  const expires = time(data.exp);
  const notBefore = time(data.nbf);
  const field = (name: string) => typeof fields[name] === "string" ? fields[name] : null;
  return summaryView({
    alg: field("alg"), typ: field("typ"), kid: field("kid"), signature: "unverified",
    expires, notBefore, issuedAt: time(data.iat),
    status: notBefore.kind === "at" && Number(notBefore.seconds) > now ? "not-yet-valid"
      : expires.kind === "absent" ? "no-expiry" : expires.kind === "unreadable" ? "unreadable"
      : Number(expires.seconds) < now ? "expired" : Number(expires.seconds) <= now + 300 ? "expires-soon" : "valid",
  });
}

export function localPayload(token: string): JwtPayload {
  const { claims, formattedJson } = object(split(token)[1]);
  return { claims, formattedJson };
}

// JSON.parse checks the grammar. Read the tokens separately to keep exact integers and repeated claim names.
function readObject(text: string) {
  const data = JSON.parse(text) as Record<string, unknown>;
  requireValid(data && typeof data === "object" && !Array.isArray(data));
  const parts = text.match(/"(?:[^"\\]|\\.)*"|[{}[\],:]|[^\s{}[\],:"]+/g);
  requireValid(parts);
  let index = 0;
  const claims: { name: string; value: string }[] = [];
  function string(part: string) {
    const value = JSON.parse(part) as string;
    requireValid(!/[\ud800-\udfff]/u.test(value));
    return value;
  }
  function value(depth: number): { pretty: string; compact: string } {
    const item = parts![index++];
    if (item !== "{" && item !== "[") {
      if (item.startsWith('"')) string(item);
      else if (/^[-0-9]/.test(item)) requireValid(Number.isFinite(Number(item)));
      return { pretty: item, compact: item };
    }
    requireValid(depth < 127);
    const end = item === "{" ? "}" : "]";
    const lines: { pretty: string; compact: string }[] = [];
    const nested = new Map<string, { pretty: string; compact: string }>();
    while (parts![index] !== end) {
      if (item === "{") {
        const name = string(parts![index++]);
        index++;
        const child = value(depth + 1);
        const key = JSON.stringify(name);
        const row = { pretty: key + ": " + child.pretty, compact: key + ":" + child.compact };
        if (depth === 0) {
          claims.push({ name, value: child.compact.startsWith('"') ? string(child.compact) : child.compact });
          lines.push(row);
        } else nested.set(name, row);
      } else lines.push(value(depth + 1));
      if (parts![index] === ",") index++;
    }
    index++;
    for (const key of [...nested.keys()].sort()) lines.push(nested.get(key)!);
    const indent = "\n" + "  ".repeat(depth);
    const content = lines.map((row) => row.pretty).join("," + indent + "  ");
    return {
      pretty: item + (content ? indent + "  " + content + indent : "") + end,
      compact: item + lines.map((row) => row.compact).join(",") + end,
    };
  }
  return { data, claims, formattedJson: value(0).pretty };
}
