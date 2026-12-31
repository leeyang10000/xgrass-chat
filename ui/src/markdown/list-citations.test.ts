import assert from "node:assert/strict";
import test from "node:test";
import type * as Md from "mdast";
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfm } from "micromark-extension-gfm";
import { buildAnswerCitations } from "../citations.ts";
import {
  parseCitationHref,
  projectCitationBlocks,
  resolveCitationRefs,
  stripCitationMarkdown,
  visibleCitationNumbersInRoot,
  type CitationResolver,
} from "./list-citations.ts";
import type { Citation } from "../types.ts";

function web(index: number, url: string, title = `W${index}`): Citation {
  return { index, kind: "web", url, title, host: new URL(url).host, snippet: `s${index}` };
}

function kb(index: number, docId: string, pageNo: number): Citation {
  return {
    index,
    kind: "kb",
    docId,
    pageNo,
    filename: `${docId}.pdf`,
    title: "Manual",
    titlePath: ["Chapter", `Section ${pageNo}`],
    snippet: `page ${pageNo}`,
  };
}

function parse(text: string): Md.Root {
  return fromMarkdown(text, {
    extensions: [gfm({ singleTilde: false })],
    mdastExtensions: [gfmFromMarkdown()],
  });
}

function project(text: string, resolver: CitationResolver, hasDefinition?: (id: string) => boolean) {
  const root = parse(text);
  const projection = projectCitationBlocks(root.children, resolver, {
    hasDefinition,
  });
  return { root, ...projection };
}

function inlineText(node: Md.Node): string {
  if ("value" in node && typeof node.value === "string") return node.value;
  if ("children" in node) {
    return (node.children as Md.Node[]).map((child) => inlineText(child)).join("");
  }
  return "";
}

function listItemTexts(root: Md.Root | readonly Md.RootContent[]): string[] {
  const texts: string[] = [];
  const walk = (node: Md.Node) => {
    if (node.type === "listItem") {
      const paragraphs = node.children.filter((child) => child.type === "paragraph") as Md.Paragraph[];
      texts.push(
        paragraphs
          .map((paragraph) => inlineText(paragraph))
          .join(" | "),
      );
    }
    if ("children" in node) {
      for (const child of node.children as Md.Node[]) walk(child);
    }
  };
  if (Array.isArray(root)) {
    for (const node of root) walk(node);
  } else {
    walk(root as Md.Root);
  }
  return texts;
}

function itemNumbers(projection: ReturnType<typeof project>): Array<number[] | undefined> {
  const listItems: Md.ListItem[] = [];
  const walk = (node: Md.Node) => {
    if (node.type === "listItem") listItems.push(node);
    if ("children" in node) for (const child of node.children as Md.Node[]) walk(child);
  };
  for (const node of projection.blocks) walk(node);
  return listItems.map((item) => projection.itemNumbers.get(item));
}

test("task-scoped cite syntax accepts positive integers and composites", () => {
  const refs = parseCitationHref("cite:t17:1,3;t24:2");
  assert.deepEqual(refs?.refs, [
    { taskId: 17, index: 1 },
    { taskId: 17, index: 3 },
    { taskId: 24, index: 2 },
  ]);
  assert.deepEqual(parseCitationHref("cite:1, 3")?.refs, [
    { index: 1 },
    { index: 3 },
  ]);
  assert.equal(parseCitationHref("cite:t0:1"), null);
  assert.equal(parseCitationHref("cite:t17:1;1"), null);
  assert.equal(parseCitationHref("https://example.com"), null);
});

test("multi-task numbering is stable regardless of report arrival order", () => {
  const task17 = {
    taskId: 17,
    citations: [web(1, "https://a.test/1"), web(2, "https://a.test/2")],
  };
  const task24 = {
    taskId: 24,
    citations: [web(1, "https://b.test/1"), web(3, "https://b.test/3")],
  };
  const first = buildAnswerCitations({ taskReports: [task24, task17] });
  const second = buildAnswerCitations({ taskReports: [task17, task24] });
  assert.deepEqual(
    first.citations.map((citation) => [citation.index, citation.url]),
    second.citations.map((citation) => [citation.index, citation.url]),
  );
  assert.deepEqual(
    first.citations.map((citation) => [citation.index, citation.url]),
    [
      [1, "https://a.test/1"],
      [2, "https://a.test/2"],
      [3, "https://b.test/3"],
      [4, "https://b.test/1"],
    ],
  );
  assert.equal(first.resolveTask(17, 1), 1);
  assert.equal(first.resolveTask(24, 1), 4);
  assert.equal(first.resolveTask(24, 3), 3);
  assert.equal(first.resolveLegacy(1), null);
  assert.equal(first.resolveLegacy(2), 2);
  assert.equal(first.resolveLegacy(3), 3);
});

test("dedupes web fragments and KB pages while preserving old-number aliases", () => {
  const scope = buildAnswerCitations({
    taskReports: [
      {
        taskId: 7,
        citations: [
          web(1, "https://a.test/x#one"),
          web(2, "https://a.test/x#two"),
          kb(3, "doc-1", 2),
          kb(4, "doc-1", 3),
        ],
      },
      {
        taskId: 8,
        citations: [kb(1, "doc-1", 2), web(2, "https://b.test")],
      },
    ],
  });
  assert.equal(scope.citations.length, 4);
  assert.equal(scope.resolveTask(7, 1), 1);
  assert.equal(scope.resolveTask(7, 2), 1);
  assert.equal(scope.resolveTask(8, 1), 3);
  assert.equal(scope.resolveTask(8, 2), 2);
  assert.equal(scope.resolveLegacy(1), null);
  assert.equal(scope.resolveLegacy(2), null);
  assert.deepEqual(
    scope.web.map((citation) => citation.index),
    [1, 2],
  );
  assert.deepEqual(
    scope.kb.map((citation) => citation.index),
    [3, 4],
  );
});

test("handoff example keeps one shared numbering for both panels", () => {
  const scope = buildAnswerCitations({
    taskReports: [
      {
        taskId: 17,
        citations: [
          web(1, "https://a.test/1"),
          kb(2, "manual", 3),
          web(3, "https://b.test/3"),
          kb(4, "manual", 4),
        ],
      },
    ],
  });
  const text =
    "- **续航**：实测为 8 小时。 [](cite:t17:2,3)\n- 建议按实际使用环境复测。";
  const projection = project(text, scope);
  assert.deepEqual(projection.visible, [2, 3]);
  assert.deepEqual(itemNumbers(projection), [[2, 3], undefined]);
  assert.deepEqual(listItemTexts(projection.blocks), [
    "续航：实测为 8 小时。 ",
    "建议按实际使用环境复测。",
  ]);
  assert.deepEqual(
    scope.web.map((citation) => citation.index),
    [1, 3],
  );
  assert.deepEqual(
    scope.kb.map((citation) => citation.index),
    [2, 4],
  );
});

test("nested lists aggregate per item and append only to their own body", () => {
  const scope = buildAnswerCitations({
    citations: [
      web(1, "https://a.test/1"),
      web(2, "https://a.test/2"),
      web(3, "https://a.test/3"),
    ],
  });
  const text =
    "- Parent with **bold** [claim A](cite:1) and [claim B](cite:3)\n  - Child **one** [1]\n  - Child two\n- Sibling [2,1]\n";
  const projection = project(text, scope);
  assert.deepEqual(itemNumbers(projection), [[1, 3], [1], undefined, [1, 2]]);
  assert.deepEqual(projection.visible, [1, 2, 3]);
  assert.deepEqual(listItemTexts(projection.blocks), [
    "Parent with bold claim A and claim B",
    "Child one ",
    "Child two",
    "Sibling ",
  ]);
});

test("headings paragraphs tables and non-list citations are stripped without badges", () => {
  const scope = buildAnswerCitations({
    citations: [web(1, "https://a.test/1"), web(2, "https://a.test/2")],
  });
  const text = [
    "# Heading [1]",
    "",
    "Plain paragraph [2] and [1,2] plus [1](cite:2).",
    "",
    "| A | B |",
    "| --- | --- |",
    "| cell [1] | cell [](cite:1) |",
    "",
    "- Only real item [2]",
  ].join("\n");
  const projection = project(text, scope);
  assert.deepEqual(projection.visible, [2]);
  assert.deepEqual(itemNumbers(projection), [[2]]);
  const output = JSON.stringify(projection.blocks);
  assert.ok(!output.includes("cite:"));
  assert.ok(!output.includes("[1]"));
  assert.ok(!output.includes("[2]"));
  const texts = [
    projection.root.children[0],
    projection.root.children[1],
  ].map((node) => JSON.stringify(node));
  assert.ok(texts[0].includes("Heading"));
  assert.ok(texts[1].includes("Plain paragraph"));
});

test("legacy markers, references, arrays, code and normal links are safe", () => {
  const scope = buildAnswerCitations({
    citations: [web(1, "https://a.test/1"), web(2, "https://a.test/2")],
  });
  const text = [
    "- Arr `arr[1]` and normal [link](https://example.com/a) and [CoinGecko][2]",
    "- Code [1](cite:2) and [1][2]",
    "- [1]: https://example.com",
    "",
    "[1]: https://example.com",
  ].join("\n");
  const projection = project(text, scope);
  assert.deepEqual(itemNumbers(projection), [
    [2],
    [1, 2],
    undefined,
  ]);
  const output = JSON.stringify(projection.blocks);
  assert.ok(output.includes("arr[1]"));
  assert.ok(output.includes("https://example.com/a"));
  assert.ok(!output.includes("cite:"));
  assert.ok(output.includes('"identifier":"1"'));
  assert.ok(output.includes("https://example.com"));
});

test("math nodes keep brackets and never trigger badges", () => {
  const scope = buildAnswerCitations({
    citations: [web(1, "https://a.test/1"), web(2, "https://a.test/2")],
  });
  const mathRoot = {
    type: "root",
    children: [
      {
        type: "list",
        ordered: false,
        spread: false,
        children: [
          {
            type: "listItem",
            spread: false,
            checked: null,
            children: [
              {
                type: "paragraph",
                children: [
                  { type: "inlineMath", value: "x [1] + y" },
                  { type: "text", value: " with [2]" },
                ],
              },
            ],
          },
        ],
      },
    ],
  } as unknown as Md.Root;
  const projection = projectCitationBlocks(mathRoot.children, scope);
  assert.deepEqual(projection.visible, [2]);
  const list = projection.blocks[0] as Md.List;
  const item = list.children[0] as Md.ListItem;
  assert.deepEqual(projection.itemNumbers.get(item), [2]);
  const paragraph = item.children[0] as Md.Paragraph;
  assert.equal((paragraph.children[0] as Md.InlineMath).value, "x [1] + y");
  assert.equal((paragraph.children[1] as Md.Text).value, " with ");
});

test("defined references win over citation-like bare numbers", () => {
  const scope = buildAnswerCitations({
    citations: [web(1, "https://a.test/1")],
  });
  const text = "- See [1]\n\n[1]: https://example.com";
  const projection = project(text, scope, (identifier) => identifier === "1");
  assert.deepEqual(projection.visible, []);
  assert.deepEqual(itemNumbers(projection), [undefined]);
  assert.ok(JSON.stringify(projection.blocks).includes('"identifier":"1"'));
});

test("an item with only a marker does not create an empty badge item", () => {
  const scope = buildAnswerCitations({
    citations: [web(1, "https://a.test/1")],
  });
  const projection = project("- [](cite:1)\n- Real [1]", scope);
  assert.deepEqual(projection.visible, [1]);
  assert.deepEqual(itemNumbers(projection), [undefined, [1]]);
});

test("ambiguous legacy markers are left literal while new scoped markers resolve", () => {
  const scope = buildAnswerCitations({
    taskReports: [
      { taskId: 1, citations: [web(1, "https://a.test/1")] },
      { taskId: 2, citations: [web(1, "https://b.test/1")] },
    ],
  });
  assert.equal(scope.resolveLegacy(1), null);
  const projection = project("- Legacy [1]\n- Scoped [](cite:t2:1)", scope);
  assert.deepEqual(itemNumbers(projection), [undefined, [2]]);
  assert.ok(listItemTexts(projection.root)[0]?.includes("[1]"));
});

test("copy stripping keeps normal links, arrays, code and formulas intact", () => {
  const text = [
    "- Fact [1] and [](cite:t17:1,3) and [claim](cite:2).",
    "- Code `x[1]` and arr[1] and [link](https://example.com/a).",
    "- Formula $x[1]$ and [CoinGecko][2].",
  ].join("\n");
  const stripped = stripCitationMarkdown(text);
  assert.ok(stripped.includes("- Fact  and  and claim."));
  assert.ok(stripped.includes("Code `x[1]` and arr[1] and [link](https://example.com/a)."));
  assert.ok(stripped.includes("Formula $x[1]$ and CoinGecko."));
  assert.ok(!stripped.includes("cite:"));
});

test("visible numbers come from the full parsed root", () => {
  const scope = buildAnswerCitations({
    taskReports: [
      {
        taskId: 3,
        citations: [web(1, "https://a.test/1"), kb(2, "kb", 9)],
      },
    ],
  });
  const root = parse("- Item [](cite:t3:2)\n\nParagraph [1]");
  assert.deepEqual(visibleCitationNumbersInRoot(root, scope), [2]);
  assert.deepEqual(
    resolveCitationRefs(parseCitationHref("cite:t3:2")!.refs, scope),
    [2],
  );
});
