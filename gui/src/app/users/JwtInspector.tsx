import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { focusWithoutHelp } from "@/app/focus";
import { guardEscape } from "@/app/workspace-commands";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import catalog from "@/generated/ui-texts.json";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";
import { FileButton } from "../files/FileDialogParts";
import "./jwt-inspector.css";

type JwtTime = { kind: "at"; value: string } | { kind: "absent" | "unreadable" };

const validity = {
  valid: "user-jwt-valid-time",
  unreadable: "user-jwt-time-unreadable",
  expired: "user-jwt-expired",
  "expires-soon": "user-jwt-expires-soon",
  "not-yet-valid": "user-jwt-not-yet-valid",
  "no-expiry": "user-jwt-no-expiry",
} as const;

export interface JwtSummary {
  header: { alg?: string | null; typ?: string | null; kid?: string | null };
  status: keyof typeof validity;
  times: Record<"iat" | "nbf" | "exp", JwtTime>;
}

export interface JwtPayload {
  claims: readonly { name: string; value: string }[];
  formattedJson: string;
}

export interface JwtInspectorProps {
  summary?: JwtSummary;
  payload?: JwtPayload;
  pending?: boolean;
  notice?: UiTextKey;
  onShowPayload: () => void;
  onHidePayload: () => void;
  onCopy: (formattedJson: string) => void;
  onClose: () => void;
  onOpen: () => void;
  onCloseAutoFocus: (event: Event) => void;
}

function Row({ name, value, label }: { name: string; value: string; label?: UiTextKey }) {
  const texts = useUiTexts();
  const key = `jwt-claim.${name}`;
  const help = label ?? (Object.hasOwn(catalog.en, key) ? key as UiTextKey : undefined);
  const fields = <>
    <dt><bdi>{name}</bdi></dt>
    <dd><bdi>{value}</bdi>{help && <WorkspaceIcon name="problems" />}</dd>
  </>;
  if (!help) return <div>{fields}</div>;
  return <WorkspaceHelp content={<><strong>{texts.label(help)}</strong> {texts.help(help)}</>}>
    <div tabIndex={0}>
      {fields}
    </div>
  </WorkspaceHelp>;
}

function Summary({ summary }: { summary: JwtSummary }) {
  const texts = useUiTexts();
  const status = validity[summary.status];
  return <>
    <WorkspaceHelp content={texts.help(status)}>
      <span className="jwt-status" data-status={summary.status} tabIndex={0}>
        <svg className="workspace-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor"
          strokeWidth="1.75" aria-hidden="true">
          <circle cx="12" cy="12" r="10" /><path d="M12 6v6l4 3" />
        </svg>
        {texts.label(status)}
      </span>
    </WorkspaceHelp>
    <dl>
      {(["iat", "nbf", "exp"] as const).map((name) => {
        const time = summary.times[name];
        return <Row key={name} name={name} value={time.kind === "at" ? time.value :
          texts.label(time.kind === "absent" ? "user-jwt-time-absent" : "user-jwt-time-unreadable")} />;
      })}
    </dl>
    <section>
      <h3>{texts.label("user-jwt-header")}</h3>
      <dl>
        {(["alg", "typ", "kid"] as const).map((name) =>
          <Row key={name} name={name} label={`user-jwt-${name}`} value={summary.header[name] ?? "—"} />)}
      </dl>
    </section>
  </>;
}

function Disclosure({ payload, json, onHidePayload }: {
  payload: JwtPayload; json: boolean; onHidePayload: () => void;
}) {
  const texts = useUiTexts();
  const title = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    title.current?.focus({ preventScroll: true });
    title.current?.scrollIntoView({ block: "start" });
  }, [json]);
  const hide = useRef(onHidePayload);
  useLayoutEffect(() => { hide.current = onHidePayload; });
  // Keep the deadline when the workspace publishes a new snapshot.
  useEffect(() => {
    const timer = setTimeout(() => hide.current(), 30_000);
    return () => clearTimeout(timer);
  }, []);

  return <section>
    <h3 ref={title} tabIndex={-1}>{texts.label(json ? "user-jwt-json" : "user-jwt-claims")}</h3>
    {json ? <pre>{payload.formattedJson}</pre> :
      <dl>
        {payload.claims.map((claim, index) => <Row key={index} name={claim.name} value={claim.value} />)}
      </dl>}
  </section>;
}

/** Mount one drawer per inspection. Drop the result when the subject changes. */
export function JwtInspector({ summary, payload, pending, notice, onShowPayload, onHidePayload,
  onCopy, onClose, onOpen, onCloseAutoFocus }: JwtInspectorProps) {
  const texts = useUiTexts();
  const close = useRef<HTMLButtonElement>(null);
  const reveal = useRef<HTMLButtonElement>(null);
  const [json, setJson] = useState(false);
  function hide() {
    setJson(false);
    focusWithoutHelp(reveal.current);
    onHidePayload();
  }
  return <Dialog open onOpenChange={(open) => { if (!open) onClose(); }}>
    <DialogContent className="workspace-overlay file-dialog jwt-inspector" lang={texts.language}
      overlayClassName="workspace-dialog-scrim jwt-scrim" onEscapeKeyDown={guardEscape}
      onCloseAutoFocus={onCloseAutoFocus} onOpenAutoFocus={(event) => {
        event.preventDefault();
        onOpen();
        focusWithoutHelp(close.current);
      }}>
      <header>
        <WorkspaceIcon name="key" />
        <DialogTitle>{texts.label("user-jwt-inspector")}</DialogTitle>
        <WorkspaceHelp content={texts.help("action-close")} side="bottom">
          <Button type="button" ref={close} variant="ghost" size="icon-sm"
            aria-label={texts.label("action-close")} onClick={onClose}>
            <WorkspaceIcon name="close" />
          </Button>
        </WorkspaceHelp>
      </header>
      <WorkspaceHelp content={texts.help("user-jwt-unverified")} side="bottom">
        <DialogDescription className="jwt-signature" tabIndex={0}>
          <WorkspaceIcon name="warning" />
          {texts.label("user-jwt-unverified")}
        </DialogDescription>
      </WorkspaceHelp>
      <div className="jwt-body">
        {summary && <Summary summary={summary} />}
        {summary && payload && <Disclosure payload={payload} json={json} onHidePayload={hide} />}
      </div>
      <footer>
        {pending && <p role="status">{texts.label("file-result-pending")}</p>}
        {notice && <p role="alert"><strong>{texts.label(notice)}</strong> {texts.help(notice)}</p>}
        {summary && <>
          {payload ? <div className="jwt-actions">
            <FileButton label="user-jwt-copy-payload" onClick={() => onCopy(payload.formattedJson)} />
            <FileButton label={json ? "user-jwt-claims" : "user-jwt-json"} onClick={() => setJson(!json)} />
          </div> : <p>
            <strong>{texts.label("user-jwt-payload-sensitive")}</strong><br />
            {texts.help("user-jwt-payload-sensitive")}
          </p>}
          <FileButton buttonRef={reveal} label={payload ? "user-jwt-hide-payload" : "user-jwt-show-payload"}
            disabled={pending && !payload} onClick={payload ? hide : onShowPayload} />
        </>}
      </footer>
    </DialogContent>
  </Dialog>;
}
