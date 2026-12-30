const outlines = {
  refresh: "M20 5v5h-5M4 19v-5h5m11-4a8 8 0 0 0-15-2m-1 6a8 8 0 0 0 15 2",
  search: "M20 20l-5-5m2-4a6 6 0 1 1-12 0 6 6 0 0 1 12 0Z",
  file: "M10 21H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h7l5 5v3m-6-8v6h6m-2 8a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm-2 0-4 4m2-2 1 1",
  unavailableFile: "M17 11V8l-5-5H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h3m2-18v6h6m-5 5 7 7m0-7-7 7",
  archive: "M4 5h16v4H4zm2 4v11h12V9m-8 4h4",
  chevron: "m9 6 6 6-6 6",
  down: "m6 9 6 6 6-6",
  settings: "m10 3-.8 2.4-2.4 1-2.4-.8-1.6 2.8 1.6 1.7v3.8l-1.6 1.7 1.6 2.8 2.4-.8 2.4 1 .8 2.4h4l.8-2.4 2.4-1 2.4.8 1.6-2.8-1.6-1.7v-3.8l1.6-1.7-1.6-2.8-2.4.8-2.4-1L14 3zm5 9a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
  folder: "M3 6h7l2 2h9v12H3zm0 4h18",
  paste: "M9 5H5v16h14V5h-4m-6-2h6v4H9zm0 9h6m-6 4h6",
  download: "M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4",
  remove: "M3 6h18M9 6V3h6v3m-10 0 1 15h12l1-15m-9 4v7m4-7v7",
  pointer: "M3 3l18 8-7 3-3 7Z",
  uploaded: "M5 3h8l6 6v12H5zm8 0v6h6m-7 9v-6m-3 3 3-3 3 3",
  upload: "M12 16V4m-4 4 4-4 4 4M4 16v4h16v-4",
  filePlus: "M5 3h8l6 6v12H5zm8 0v6h6m-7 3v6m-3-3h6",
  close: "m6 6 12 12M18 6 6 18",
  plus: "M12 5v14M5 12h14",
  save: "M5 3h12l4 4v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm2 0v6h9V3m-9 18v-8h10v8",
  servers: "M4 4h16v6H4zm0 10h16v6H4zM7 7h1m-1 10h1",
  users: "M4 20v-2a4 4 0 0 1 4-4h3a4 4 0 0 1 4 4v2m3-6a4 4 0 0 1 3 4v2m-8-13a3.5 3.5 0 1 1-7 0 3.5 3.5 0 0 1 7 0Zm3-3a3 3 0 0 1 0 6",
  key: "M13 13a5 5 0 1 0-2-2l-7 7v3h3l2-2v-2h2l2-2Z",
  contexts: "m12 4 8 4-8 4-8-4 8-4Zm-8 8 8 4 8-4m-16 4 8 4 8-4",
  linker: "M8 16l2.5-2.5M13.5 10.5 16 8m-7 10a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM21 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
  yaml: "M7 21H5V3h9l5 5v13h-2M14 3v6h5m-9 4-2 2 2 2m4-4 2 2-2 2",
  problems: "M12 8v5m0 3v.2m9-4.2a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z",
  check: "m8 12 3 3 5-6m5 3a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z",
  error: "m9 9 6 6m0-6-6 6m12-3a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z",
  warning: "M12 4 3 20h18L12 4Zm0 6v4m0 3v.2",
  changed: "M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
} as const;

export function WorkspaceIcon({ name, className }: { name: keyof typeof outlines; className?: string }) {
  return (
    <svg
      className={className ? `workspace-icon ${className}` : "workspace-icon"}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d={outlines[name]} />
    </svg>
  );
}

export function WorkspaceBrandMark() {
  return (
    <span className="workspace-brand-mark" aria-hidden="true">
      <img
        className="workspace-brand-mark-image"
        src={`${import.meta.env.BASE_URL}branding/kubesmith-icon.png`}
        alt=""
      />
    </span>
  );
}
