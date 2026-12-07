import { useState } from "react";
import type { ScheduleRecord } from "../types";
import { formatDateTime } from "../format";
import { Icon } from "../icons";

export function ScheduleCard({
  schedule,
  tone = "created",
  occurrenceAt,
}: {
  schedule: ScheduleRecord;
  tone?: "created" | "reminder";
  occurrenceAt?: number | string;
}) {
  const [open, setOpen] = useState(false);
  const frequency =
    tone === "reminder" && occurrenceAt
      ? `触发于 ${formatDateTime(occurrenceAt)}`
      : schedule.frequency || "自定义";

  return (
    <div className="schedule-card" data-tone={tone}>
      <div className="schedule-card-row">
        <span className="schedule-icon">
          <Icon name="clock" size={18} />
        </span>
        <div className="schedule-body">
          {tone === "reminder" ? <span className="reminder-badge">提醒 · 已触发</span> : null}
          <div className="schedule-title">{schedule.title || "自动化任务"}</div>
          <div className="schedule-frequency">{frequency}</div>
        </div>
        <button
          type="button"
          className="open-button"
          onClick={() => setOpen((value) => !value)}
        >
          {open ? "收起" : "打开"}
        </button>
      </div>

      <dl className="schedule-detail" hidden={!open}>
        <dt>下次</dt>
        <dd>{schedule.nextAt ? formatDateTime(schedule.nextAt) : "无"}</dd>
        <dt>规则</dt>
        <dd>
          <pre>{schedule.rrule || ""}</pre>
        </dd>
        {schedule.prompt ? (
          <>
            <dt>任务</dt>
            <dd>{schedule.prompt}</dd>
          </>
        ) : null}
        {schedule.timeZone ? (
          <>
            <dt>时区</dt>
            <dd>{schedule.timeZone}</dd>
          </>
        ) : null}
      </dl>
    </div>
  );
}
