import { createContextClient } from './context-client';
import type { ContextCommands } from '@/transport/transport';

const subject = { id: { workspaceId: 'w', sequence: '1' }, revision: '2' };
const server = { workspaceId: 'w', documentId: { workspaceId: 'w', sequence: '1' }, revision: '2', kind: 'cluster' as const, index: 0 };
const user = { ...server, kind: 'user' as const, index: 0 };
const document = { id: subject.id, revision: subject.revision, entries: { contexts: { kind: 'available' as const, rows: [] }, clusters: { kind: 'available' as const, rows: [] }, users: { kind: 'available' as const, rows: [] } } };

test('opens the context draft after a successful Linker suggestion', async () => {
  const api = { suggestName: vi.fn().mockResolvedValue({ subject, name: 'dev-copy' }) } as unknown as ContextCommands;
  const client = createContextClient(api, { notify: () => {}, leave: (proceed) => proceed(), refresh: () => {} });
  client.published(document as never, {} as never);
  const opened = vi.fn();
  client.startLink(subject, server, user, opened);
  await vi.waitFor(() => expect(opened).toHaveBeenCalledOnce());
  expect(client.snapshot().session?.target).toEqual({ kind: 'new' });
  expect(client.snapshot().session?.draft.name).toBe('dev-copy');
  expect(client.snapshot().session?.draft.server).toEqual(server);
  expect(client.snapshot().session?.draft.user).toEqual(user);
});
