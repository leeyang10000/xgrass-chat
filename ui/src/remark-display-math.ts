/**
 * remark-math keeps a one-line `$$…$$` paragraph as inline math. Promote that
 * paragraph to display math, matching the harness (a `$$…$$` that is the whole
 * content of its block renders as a formula block).
 */

interface MdastNode {
  type: string;
  value?: string;
  children?: MdastNode[];
  position?: {
    start?: { offset?: number };
    end?: { offset?: number };
  };
}

function displayMathNode(value: string, position: MdastNode["position"]): MdastNode {
  return {
    type: "math",
    value,
    position,
    // Mirrors the node remark-math builds for fenced `$$` blocks, so
    // remark-rehype hands rehype-katex a `code.language-math.math-display`.
    data: {
      hName: "pre",
      hChildren: [
        {
          type: "element",
          tagName: "code",
          properties: { className: ["language-math", "math-display"] },
          children: [{ type: "text", value }],
        },
      ],
    },
  } as MdastNode;
}

export function remarkDisplayMath() {
  return (tree: MdastNode, file: { value?: unknown }) => {
    const source = String(file.value ?? "");
    const walk = (node: MdastNode) => {
      if (!Array.isArray(node.children)) return;
      node.children = node.children.map((child) => {
        const math =
          child.type === "paragraph" && child.children?.length === 1
            ? child.children[0]
            : null;
        const start = math?.position?.start?.offset;
        if (
          math?.type === "inlineMath" &&
          typeof math.value === "string" &&
          typeof start === "number" &&
          source.startsWith("$$", start)
        ) {
          return displayMathNode(math.value, child.position);
        }
        walk(child);
        return child;
      });
    };
    walk(tree);
  };
}
