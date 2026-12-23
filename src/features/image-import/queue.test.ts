import { describe, expect, it } from "vitest";
import type { ImageInspectionResult } from "../../types/image";
import {
  addInspectionResults,
  applyThumbnailResults,
  inspectionForWorkflow,
  removeQueueItem,
  validQueueCount,
  validQueueSize,
} from "./queue";

const readyResult = (path: string, size: number): ImageInspectionResult => ({
  status: "ready",
  image: {
    path,
    filename: path.slice(path.lastIndexOf("/") + 1),
    extension: "png",
    format: "png",
    width: 2,
    height: 3,
    fileSizeBytes: size,
  },
});

describe("image import queue", () => {
  it("accepts SVG for conversion and resize and isolates it in mixed compression batches", () => {
    const vector: ImageInspectionResult = {
      status: "ready",
      image: { path: "/art/logo.SVG", filename: "logo.SVG", extension: "svg", format: "svg", width: 60, height: 30, fileSizeBytes: 80, requiresCopy: true },
    };
    expect(inspectionForWorkflow(vector, "resize")).toBe(vector);
    expect(inspectionForWorkflow(vector, "convert")).toBe(vector);
    const batch = [vector, readyResult("/art/tile.png", 50)].map((result) => inspectionForWorkflow(result, "compress"));
    const queue = addInspectionResults([], batch);
    expect(validQueueCount(queue)).toBe(1);
    expect(validQueueSize(queue)).toBe(50);
    expect(queue[0]).toMatchObject({ status: "error", error: { message: expect.stringContaining("Convert or Resize") } });
  });

  it("does not add the same path twice", () => {
    const queue = addInspectionResults([], [readyResult("/images/a.png", 10)]);
    const unchanged = addInspectionResults(queue, [
      readyResult("/images/a.png", 10),
      readyResult("/other/a.png", 20),
    ]);

    expect(unchanged.map((item) => item.path)).toEqual([
      "/images/a.png",
      "/other/a.png",
    ]);
  });

  it("appends discovered images without reordering the existing queue", () => {
    const existing = addInspectionResults([], [
      readyResult("/existing/z.png", 10),
      readyResult("/existing/a.png", 20),
    ]);
    const updated = addInspectionResults(existing, [
      readyResult("/folder/a.png", 30),
      readyResult("/existing/z.png", 10),
      readyResult("/folder/b.png", 40),
    ]);
    expect(updated.map((item) => item.path)).toEqual([
      "/existing/z.png",
      "/existing/a.png",
      "/folder/a.png",
      "/folder/b.png",
    ]);
  });

  it("removes one item without affecting the rest", () => {
    const queue = addInspectionResults([], [
      readyResult("/images/a.png", 10),
      readyResult("/images/b.png", 20),
    ]);

    expect(removeQueueItem(queue, "/images/a.png").map((item) => item.path)).toEqual([
      "/images/b.png",
    ]);
  });

  it("counts only valid file sizes", () => {
    const errorResult: ImageInspectionResult = {
      status: "error",
      path: "/images/broken.png",
      filename: "broken.png",
      extension: "png",
      error: { code: "invalidImage", message: "Invalid image." },
    };
    const queue = addInspectionResults([], [readyResult("/images/a.png", 42), errorResult]);

    expect(validQueueSize(queue)).toBe(42);
    expect(validQueueCount(queue)).toBe(1);
  });

  it("attaches thumbnails without changing missing or error queue items", () => {
    const queue = addInspectionResults([], [
      readyResult("/images/a.png", 10),
      readyResult("/images/b.png", 20),
    ]);
    const updated = applyThumbnailResults(
      queue,
      [
        {
          status: "ready",
          path: "/images/a.png",
          thumbnailPath: "/cache/a.png",
          width: 128,
          height: 64,
        },
      ],
      (path) => `asset:${path}`,
    );

    expect(updated[0].status === "ready" && updated[0].thumbnail).toEqual({
      status: "ready",
      url: "asset:/cache/a.png",
    });
    expect(updated[1].status === "ready" && updated[1].thumbnail.status).toBe("pending");
  });
});
