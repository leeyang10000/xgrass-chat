import { useEffect, useState } from "react";
import { useLocale } from "../../lib/locale";
import { PreviewSkeleton } from "../../lib/skeleton";

const MAX_SLIDES = 300;
const MAX_IMAGES_PER_SLIDE = 8;

interface SlideView {
  index: number;
  lines: string[];
  images: string[];
}

const IMAGE_MIME: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  bmp: "image/bmp",
  webp: "image/webp",
  svg: "image/svg+xml",
};

function paragraphLines(xml: string): string[] {
  const doc = new DOMParser().parseFromString(xml, "application/xml");
  const paragraphs = Array.from(doc.getElementsByTagNameNS("*", "p"));
  const lines: string[] = [];
  for (const paragraph of paragraphs) {
    const runs = Array.from(paragraph.getElementsByTagNameNS("*", "t"));
    const line = runs
      .map((run) => run.textContent ?? "")
      .join("")
      .trim();
    if (line) lines.push(line);
  }
  if (lines.length > 0) return lines;
  // A shape may carry text outside an `a:p` wrapper; keep it rather than
  // showing an empty slide.
  return Array.from(doc.getElementsByTagNameNS("*", "t"))
    .map((run) => (run.textContent ?? "").trim())
    .filter((line) => line.length > 0);
}

function resolveTarget(base: string, target: string): string {
  const parts = base.split("/");
  parts.pop();
  for (const part of target.split("/")) {
    if (part === "..") parts.pop();
    else if (part !== "." && part !== "") parts.push(part);
  }
  return parts.join("/");
}

async function slideImages(
  zip: { file: (path: string) => { async: (type: "text") => Promise<string> } | null },
  slideNumber: number,
): Promise<string[]> {
  const relsPath = `ppt/slides/_rels/slide${slideNumber}.xml.rels`;
  const rels = zip.file(relsPath);
  if (!rels) return [];
  const doc = new DOMParser().parseFromString(await rels.async("text"), "application/xml");
  const relationships = Array.from(doc.getElementsByTagNameNS("*", "Relationship"));
  const targets: string[] = [];
  for (const relationship of relationships) {
    const type = relationship.getAttribute("Type") ?? "";
    const target = relationship.getAttribute("Target") ?? "";
    if (!type.endsWith("/image") || !target) continue;
    const path = resolveTarget(`ppt/slides/slide${slideNumber}.xml`, target);
    if (!targets.includes(path)) targets.push(path);
    if (targets.length >= MAX_IMAGES_PER_SLIDE) break;
  }
  const images: string[] = [];
  for (const path of targets) {
    const entry = zip.file(path) as
      | { async: (type: "base64") => Promise<string> }
      | null;
    if (!entry) continue;
    const extension = path.split(".").pop()?.toLowerCase() ?? "";
    const mime = IMAGE_MIME[extension];
    if (!mime) continue;
    images.push(`data:${mime};base64,${await entry.async("base64")}`);
  }
  return images;
}

/** PPTX decks via JSZip: slide text and embedded images, not pixel-perfect layout. */
export function SlidesPreview({ bytes }: { bytes: ArrayBuffer }) {
  const { t } = useLocale();
  const [slides, setSlides] = useState<SlideView[]>([]);
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    setSlides([]);
    setError("");
    void (async () => {
      try {
        type ZipEntry = {
          async: {
            (type: "text"): Promise<string>;
            (type: "base64"): Promise<string>;
          };
        };
        type ZipModule = {
          loadAsync: (data: ArrayBuffer) => Promise<{
            file: (path: string) => ZipEntry | null;
            files: Record<string, unknown>;
          }>;
          default?: ZipModule;
        };
        const module = (await import("jszip")) as unknown as ZipModule;
        const JSZip = module.default ?? module;
        const zip = await JSZip.loadAsync(bytes);
        const slidePaths = Object.keys(zip.files)
          .filter((path) => /^ppt\/slides\/slide\d+\.xml$/.test(path))
          .sort((left, right) => {
            const leftNumber = Number(left.match(/slide(\d+)\.xml$/)?.[1] ?? 0);
            const rightNumber = Number(right.match(/slide(\d+)\.xml$/)?.[1] ?? 0);
            return leftNumber - rightNumber;
          });
        const next: SlideView[] = [];
        for (const path of slidePaths.slice(0, MAX_SLIDES)) {
          const slideNumber = Number(path.match(/slide(\d+)\.xml$/)?.[1] ?? next.length + 1);
          const entry = zip.file(path);
          if (!entry) continue;
          const xml = await entry.async("text");
          const images = await slideImages(zip, slideNumber);
          next.push({ index: slideNumber, lines: paragraphLines(xml), images });
        }
        if (!cancelled) setSlides(next);
      } catch (reason) {
        if (!cancelled) setError((reason as Error)?.message || String(reason));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [bytes]);

  if (error) return <div className="attachment-preview-note">{error}</div>;
  if (slides.length === 0) {
    return <PreviewSkeleton label={t("attachment.loading")} />;
  }
  return (
    <div className="attachment-preview-slides">
      {slides.map((slide) => (
        <section key={slide.index} className="attachment-preview-slide">
          <header className="attachment-preview-slide-head">
            {t("attachment.slide", { slide: slide.index })}
          </header>
          {slide.lines.length > 0 ? (
            <div className="attachment-preview-slide-text">
              {slide.lines.map((line, index) => (
                <p key={index}>{line}</p>
              ))}
            </div>
          ) : (
            <div className="attachment-preview-slide-empty">{t("attachment.noText")}</div>
          )}
          {slide.images.length > 0 ? (
            <div className="attachment-preview-slide-images">
              {slide.images.map((src, index) => (
                <img key={index} src={src} alt="" loading="lazy" />
              ))}
            </div>
          ) : null}
        </section>
      ))}
      {slides.length >= MAX_SLIDES ? (
        <div className="attachment-preview-note">
          {t("attachment.slidesCapped", { shown: MAX_SLIDES })}
        </div>
      ) : null}
    </div>
  );
}
