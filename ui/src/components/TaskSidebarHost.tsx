import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  type ReactNode,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { detectTaskSidebarWidth } from "../lib/taskList";
import {
  TASK_SIDEBAR_LOCK_PX,
  isSidebarSwipeIgnoreTarget,
  sidebarOverlayActive,
  sidebarProgressFromDrag,
  sidebarShouldOpen,
  sidebarSwipeMayStart,
} from "../lib/taskSidebarMotion";
import { useLocale } from "../lib/locale";

interface DragSession {
  pointerId: number;
  startX: number;
  startY: number;
  lastX: number;
  lastT: number;
  velocityX: number;
  locked: boolean;
  width: number;
}

function reducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/**
 * Keeps the main-agent task rail mounted so open/close can animate with
 * transform (mobile overlay swipe follows the finger; desktop width slides).
 */
export function TaskSidebarHost({
  open,
  onOpenChange,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  children: ReactNode;
}) {
  const { t } = useLocale();
  const slotRef = useRef<HTMLDivElement>(null);
  const dragRef = useRef<DragSession | null>(null);
  const openRef = useRef(open);
  openRef.current = open;

  const setProgress = useCallback((value: number, dragging: boolean) => {
    const slot = slotRef.current;
    const body = slot?.parentElement;
    if (!slot || !body) return;
    body.style.setProperty("--task-sidebar-progress", String(value));
    if (dragging) body.setAttribute("data-sidebar-dragging", "");
    else body.removeAttribute("data-sidebar-dragging");
  }, []);

  useLayoutEffect(() => {
    const slot = slotRef.current;
    const body = slot?.parentElement;
    if (!slot || !body) return;
    slot.style.setProperty(
      "--task-sidebar-width",
      `${detectTaskSidebarWidth()}px`,
    );
    body.style.setProperty("--task-sidebar-progress", open ? "1" : "0");
    const frame = window.requestAnimationFrame(() => {
      body.setAttribute("data-sidebar-motion", "");
    });
    return () => window.cancelAnimationFrame(frame);
  }, []);

  useLayoutEffect(() => {
    if (dragRef.current) return;
    setProgress(open ? 1 : 0, false);
  }, [open, setProgress]);

  const skipClickRef = useRef(false);

  const finishDrag = (session: DragSession, clientX: number) => {
    const now = performance.now();
    const dt = Math.max(1, now - session.lastT);
    const sampleV = ((clientX - session.lastX) / dt) * 1000;
    const velocityX =
      Math.abs(sampleV) > Math.abs(session.velocityX) ? sampleV : session.velocityX;
    const progress = sidebarProgressFromDrag(
      openRef.current,
      clientX - session.startX,
      session.width,
    );
    const next = sidebarShouldOpen(progress, velocityX);
    skipClickRef.current = Math.abs(clientX - session.startX) > TASK_SIDEBAR_LOCK_PX;
    dragRef.current = null;
    setProgress(next ? 1 : 0, false);
    if (next !== openRef.current) onOpenChange(next);
  };

  const beginDrag = (
    event: ReactPointerEvent<HTMLElement>,
    locked: boolean,
    fromOpen: boolean,
  ) => {
    if (event.pointerType === "mouse" && event.button !== 0) return false;
    if (!sidebarOverlayActive()) return false;
    if (isSidebarSwipeIgnoreTarget(event.target)) return false;
    if (!fromOpen && !sidebarSwipeMayStart(false, event.clientX)) return false;
    const slot = slotRef.current;
    const sidebar = slot?.querySelector<HTMLElement>(".task-sidebar");
    const width = sidebar?.getBoundingClientRect().width || 280;
    dragRef.current = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      lastX: event.clientX,
      lastT: performance.now(),
      velocityX: 0,
      locked,
      width,
    };
    if (locked) event.currentTarget.setPointerCapture(event.pointerId);
    return true;
  };

  const onEdgePointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (beginDrag(event, false, false)) {
      event.currentTarget.setPointerCapture(event.pointerId);
    }
  };

  const onRailPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!openRef.current) return;
    beginDrag(event, false, true);
  };

  const onScrimPointerDown = (event: ReactPointerEvent<HTMLButtonElement>) => {
    beginDrag(event, true, true);
  };

  const onPointerMove = (event: ReactPointerEvent<HTMLElement>) => {
    const session = dragRef.current;
    if (!session || session.pointerId !== event.pointerId) return;
    const dx = event.clientX - session.startX;
    const dy = event.clientY - session.startY;
    if (!session.locked) {
      if (Math.abs(dx) < TASK_SIDEBAR_LOCK_PX && Math.abs(dy) < TASK_SIDEBAR_LOCK_PX) {
        return;
      }
      if (Math.abs(dy) > Math.abs(dx)) {
        dragRef.current = null;
        setProgress(openRef.current ? 1 : 0, false);
        return;
      }
      session.locked = true;
      event.currentTarget.setPointerCapture(event.pointerId);
    }
    const now = performance.now();
    const dt = Math.max(1, now - session.lastT);
    session.velocityX = ((event.clientX - session.lastX) / dt) * 1000;
    session.lastX = event.clientX;
    session.lastT = now;
    if (!reducedMotion()) {
      setProgress(
        sidebarProgressFromDrag(openRef.current, dx, session.width),
        true,
      );
    }
  };

  const onPointerUp = (event: ReactPointerEvent<HTMLElement>) => {
    const session = dragRef.current;
    if (!session || session.pointerId !== event.pointerId) return;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    if (!session.locked) {
      dragRef.current = null;
      return;
    }
    finishDrag(session, event.clientX);
  };

  const onScrimClick = () => {
    if (dragRef.current) return;
    if (skipClickRef.current) {
      skipClickRef.current = false;
      return;
    }
    onOpenChange(false);
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && openRef.current && sidebarOverlayActive()) {
        onOpenChange(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onOpenChange]);

  return (
    <>
      <div
        ref={slotRef}
        className="task-sidebar-slot"
        data-open={open || undefined}
        inert={!open ? true : undefined}
        aria-hidden={!open}
        onPointerDown={onRailPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        {children}
      </div>
      <button
        type="button"
        className="task-sidebar-scrim"
        tabIndex={open ? 0 : -1}
        aria-label={t("tasklist.hideSidebar")}
        aria-hidden={!open}
        onClick={onScrimClick}
        onPointerDown={onScrimPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      />
      <div
        className="task-sidebar-edge"
        aria-hidden="true"
        hidden={open}
        onPointerDown={onEdgePointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      />
    </>
  );
}
