import type { ReactNode } from "react";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import { EntryEditor } from "../EntryEditor";
import { ClusterForm } from "./ClusterForm";
import type { EditorProps } from "./cluster-client";
import { modified } from "./draft";

type Props = EditorProps & { document: DocumentSummaryDto; summary: ReactNode };

export function ClusterPanel({ client, state, ...props }: Props) {
  const { session, busy, loading, prompt } = state;
  return <EntryEditor {...props} client={client} session={session} busy={busy} loading={loading}
    modal={!!prompt} dirty={modified(session)} collection="clusters"
    render={(disabled) => session && <ClusterForm session={session} client={client} shared={props.shared} disabled={disabled} />} />;
}
