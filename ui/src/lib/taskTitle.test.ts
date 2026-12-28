import test from "node:test";
import assert from "node:assert/strict";
import { taskFirstLine, taskRowTitle } from "./taskTitle.ts";

test("taskRowTitle prefers the dispatch short title", () => {
  assert.equal(
    taskRowTitle(
      2,
      "in /Users/example/.xgrass-chat/workspace/snake.html 原地修改（同一个文件，不要新建副本）",
      "修改贪吃蛇",
    ),
    "#2 修改贪吃蛇",
  );
});

test("taskRowTitle falls back to the first instruction line", () => {
  assert.equal(taskRowTitle(7, "写周报\n根据附件汇总", ""), "#7 写周报");
  assert.equal(taskRowTitle(7, "   ", undefined), "#7");
  assert.equal(taskFirstLine("a\nb"), "a");
});
