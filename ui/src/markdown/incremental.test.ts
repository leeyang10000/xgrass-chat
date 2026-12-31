import test from "node:test";
import assert from "node:assert/strict";
import { fromMarkdown } from "mdast-util-from-markdown";
import { IncrementalMarkdownParser } from "./incremental.ts";
import { sanitizeStreamingCitations } from "../citations.ts";
import { buildAnswerCitations } from "../citations.ts";
import { projectCitationBlocks } from "./list-citations.ts";

function parse(text: string) {
  return fromMarkdown(text);
}

test("keeps the last two blocks in the tail until a third can freeze", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const one = parser.update("alpha\n\n");
  assert.equal(one.frozen.length, 0);
  assert.equal(one.tail.length, 1);

  const two = parser.update("alpha\n\nbeta\n\n");
  assert.equal(two.frozen.length, 0);
  assert.equal(two.tail.length, 2);

  const three = parser.update("alpha\n\nbeta\n\ngamma\n\n");
  assert.equal(three.frozen.length, 1);
  assert.equal(three.tail.length, 2);
  assert.equal(three.frozen[0]?.node.type, "paragraph");
});

test("identical text returns the previous freeze split", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const first = parser.update("hello\n\nworld\n");
  const second = parser.update("hello\n\nworld\n");
  assert.equal(first, second);
});

test("non-append input bumps generation and drops the frozen prefix", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const first = parser.update("alpha\n\nbeta\n\ngamma\n\n");
  assert.ok(first.frozen.length > 0);
  const reset = parser.update("other\n\n");
  assert.ok(reset.generation > first.generation);
  assert.equal(reset.frozen.length, 0);
});

test("appending to a frozen document only reparses the tail", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const before = parser.update("alpha\n\nbeta\n\ngamma");
  const after = parser.update("alpha\n\nbeta\n\ngamma more");
  assert.equal(after.generation, before.generation);
  assert.equal(after.frozen.length, before.frozen.length);
  assert.equal(after.frozen[0]?.key, before.frozen[0]?.key);
  assert.ok(after.tail.length >= 1);
});

test("citation markers split across chunks resolve only when complete and sources arrive", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const scope = buildAnswerCitations({
    taskReports: [
      {
        taskId: 17,
        citations: [
          { index: 1, kind: "web", url: "https://a.test/1" },
          { index: 3, kind: "web", url: "https://a.test/3" },
        ],
      },
    ],
  });
  const chunks = [
    "Intro\n\nSecond\n\n- Fact [](cite:t17:1",
    ",3)",
  ];
  let text = "";
  let partialVisible: number[] = [];
  for (const [index, chunk] of chunks.entries()) {
    text += chunk;
    const safe = sanitizeStreamingCitations(text, true);
    const { frozen, tail } = parser.update(safe);
    const projection = projectCitationBlocks(
      [...frozen, ...tail].map((block) => block.node),
      scope,
    );
    if (index === 0) partialVisible = projection.visible;
    else assert.deepEqual(projection.visible, [1, 3]);
  }
  assert.deepEqual(partialVisible, []);
  assert.ok(text.includes("[](cite:t17:1,3)"));
});

test("frozen blocks pick up a late source catalogue on the next render", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const first = parser.update(
    "- **First**: value [](cite:t17:1)\n\n- **Second**: other\n\nTail\n\nMore\n\nEnd\n\n",
  );
  const blocks = [...first.frozen, ...first.tail].map((block) => block.node);
  const empty = buildAnswerCitations({ taskReports: [{ taskId: 17, citations: [] }] });
  assert.deepEqual(projectCitationBlocks(blocks, empty).visible, []);
  const late = buildAnswerCitations({
    taskReports: [
      {
        taskId: 17,
        citations: [{ index: 1, kind: "web", url: "https://a.test/1" }],
      },
    ],
  });
  assert.deepEqual(projectCitationBlocks(blocks, late).visible, [1]);
  assert.ok(first.frozen.some((block) => block.node.type === "list"));
});
