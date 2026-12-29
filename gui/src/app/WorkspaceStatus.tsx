import type { WorkspaceTotalsDto } from "@bindings/WorkspaceTotalsDto";
import type { WorkspaceState } from "@/app/workspace-client";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { monitorFailure, startupFailures } from "@/app/workspace-text";
import { Button } from "@/components/ui/button";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";

const totalsLabels = {
  fileRowCount: "count-files",
  openDocumentCount: "count-open-documents",
  backupRowCount: "group-backups",
  changedDocumentCount: "count-changed-files",
  knownErrorCount: "count-errors",
  knownWarningCount: "count-warnings",
  pendingSourceCount: "count-pending-sources",
  unavailableSourceCount: "count-unavailable-sources",
  unavailableDocumentCount: "count-unavailable-documents",
} as const satisfies Record<keyof WorkspaceTotalsDto, UiTextKey>;

const totalsIcons = {
  changedDocumentCount: "changed",
  knownErrorCount: "error",
  knownWarningCount: "warning",
} as const satisfies Partial<Record<keyof WorkspaceTotalsDto, string>>;

export function WorkspaceTotals({ totals }: { totals: WorkspaceTotalsDto }) {
  const texts = useUiTexts();
  return (
    <footer className="workspace-totals" aria-label={texts.label("workspace-status")}>
      <ul>
        {(Object.keys(totalsLabels) as (keyof WorkspaceTotalsDto)[]).map((field) => {
          const icon = field in totalsIcons ? totalsIcons[field as keyof typeof totalsIcons] : undefined;
          return (
            <li key={field} title={texts.help(totalsLabels[field])}>
              {icon && <WorkspaceIcon name={icon} className={`workspace-total-${icon}`} />}
              {texts.label(totalsLabels[field], { count: totals[field] })}
            </li>
          );
        })}
      </ul>
    </footer>
  );
}

export function WorkspaceActivity({ state, retry }: { state: WorkspaceState; retry: () => void }) {
  const texts = useUiTexts();
  const { snapshot, status } = state;
  const feedback = status === "failed" ? "workspace-read-failed" : status === "stale" ? "workspace-stale" : null;
  const notices = new Set<UiTextKey>();
  if (!snapshot && status === "loading") {
    notices.add("startup-initializing");
  }
  if (snapshot) {
    const { startup, monitor, progress } = snapshot;
    switch (startup.kind) {
      case "initializing":
        notices.add("startup-initializing");
        break;
      case "loading":
        notices.add("startup-loading");
        break;
      case "awaiting-reconciliation":
        notices.add("monitor-reconciling");
        break;
      case "ready":
      case "browser-empty":
        notices.add(progress.reconciliationPending || monitor.kind === "reconciling"
          ? "monitor-reconciling" : "startup-ready");
        break;
      case "incomplete":
        notices.add("startup-incomplete");
        notices.add(startupFailures[startup.reason]);
        break;
    }
    switch (monitor.kind) {
      case "off":
        if (startup.kind === "ready" || startup.kind === "browser-empty" || startup.kind === "incomplete") {
          notices.add("monitor-off");
        }
        break;
      case "reconciling":
        notices.add("monitor-reconciling");
        break;
      case "ready":
        notices.add(progress.reconciliationPending ? "monitor-reconciling" : "monitor-ready");
        break;
      case "degraded":
        notices.add("monitor-degraded");
        notices.add(monitorFailure(monitor.reason));
        break;
    }
  }

  const progress = snapshot?.progress;
  const showProgress = progress && (
    progress.attempted !== null ||
    progress.remaining !== null ||
    (snapshot.startup.kind !== "ready" && snapshot.startup.kind !== "browser-empty")
  );

  return (
    <div className="workspace-activity">
      <div role="status" aria-label={texts.label("workspace-status")} className="workspace-activity-text">
        {feedback && <strong className="workspace-attention">{texts.label(feedback)}</strong>}
        {[...notices].map((notice) => <span key={notice} title={texts.help(notice)}>{texts.label(notice)}</span>)}
        {showProgress && (
          <>
            <span>{texts.label("progress-attempted", { count: progress.attempted ?? texts.label("unavailable") })}</span>
            <span>{texts.label("progress-remaining", { count: progress.remaining ?? texts.label("unavailable") })}</span>
          </>
        )}
      </div>
      {feedback && (
        <WorkspaceHelp content={texts.help("action-retry")} side="bottom">
          <Button type="button" variant="outline" size="sm" className="workspace-action" onClick={retry}>
            {texts.label("action-retry")}
          </Button>
        </WorkspaceHelp>
      )}
    </div>
  );
}
