import { HarnessClient } from './harnessClient';
import {
  ClaimedKey,
  ConnectionSource,
  LanBinding,
  ManualNode,
  NodeMeta,
  SessionRef,
} from './models';
import { RelayAccess } from './relay';

export interface NodeSession {
  ref: SessionRef;
  client: HarnessClient;
  meta: NodeMeta;
  /** Internal only; never placed in navigation params or logs. */
  token: string | null;
  relayAccess: RelayAccess | null;
  claimedKeyId: string | null;
  dispose: () => Promise<void>;
}

export interface StoredAccountSession {
  token: string;
  serverUrl: string;
  user: {
    id: string;
    email: string;
    createdAt: string;
    role: string;
  };
}

export interface StoredBindings {
  lan: LanBinding[];
  manual: ManualNode[];
}

export interface ConnectTarget {
  harnessId: string | null;
  name: string;
  origin: string;
  source: ConnectionSource;
  token: string;
  pinnedCertPem: string | null;
  allowLoopbackHttp: boolean;
  relayAccess?: RelayAccess | null;
  claimedKeyId?: string | null;
  accountKey?: ClaimedKey | null;
}

export function createDisposableSession(dispose: () => Promise<void>): () => Promise<void> {
  let done = false;
  return async () => {
    if (done) return;
    done = true;
    try {
      await dispose();
    } catch {
      // Session cleanup is best-effort; overlays/streams are still cleared.
    }
  };
}
