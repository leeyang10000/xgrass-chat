import { HarnessError } from './errors';
import { NodeSession } from './session';
import { TaskPreviewPayload, taskPreviewFromJson } from './models';

/** Read-only task detail loader; never mutates tasks or opens a second event stream. */
export class TaskRepository {
  private readonly currentSession: () => NodeSession | null;
  private readonly isSessionCurrent: (session: NodeSession) => boolean;
  private readonly onAuthFailure: (session: NodeSession, error: HarnessError) => void;

  constructor(deps: {
    currentSession: () => NodeSession | null;
    isSessionCurrent: (session: NodeSession) => boolean;
    onAuthFailure: (session: NodeSession, error: HarnessError) => void;
  }) {
    this.currentSession = deps.currentSession;
    this.isSessionCurrent = deps.isSessionCurrent;
    this.onAuthFailure = deps.onAuthFailure;
  }

  async load(taskId: number): Promise<TaskPreviewPayload> {
    if (!Number.isInteger(taskId) || taskId <= 0) {
      throw new HarnessError('任务 ID 无效', { code: 'invalid_task', source: 'CLIENT' });
    }
    const session = this.currentSession();
    if (!session) {
      throw new HarnessError('尚未连接节点', { code: 'not_connected', source: 'CLIENT' });
    }
    const generation = session.ref.generation;
    try {
      const payload = await session.client.getJson(`/api/tasks/${taskId}/preview`);
      if (!payload) {
        throw new HarnessError('任务不存在或已删除', {
          status: 404,
          code: 'not_found',
          source: 'NODE',
        });
      }
      if (!this.isSessionCurrent(session) || session.ref.generation !== generation) {
        throw new HarnessError('节点已切换，任务响应已丢弃', {
          code: 'stale_connection',
          stale: true,
          aborted: true,
          source: 'CLIENT',
        });
      }
      return taskPreviewFromJson(payload);
    } catch (error) {
      if (error instanceof HarnessError && error.isNodeAuthRejected && this.isSessionCurrent(session)) {
        this.onAuthFailure(session, error);
      }
      throw error;
    }
  }
}

export function taskErrorKey(error: unknown): string {
  if (error instanceof HarnessError) {
    if (error.status === 403) return 'task.forbidden';
    if (error.status === 404) return 'task.notFound';
    if (error.status === 401) return 'common.unauthorized';
    if (error.network) return 'common.networkError';
    return 'task.loadFailed';
  }
  return 'task.loadFailed';
}
