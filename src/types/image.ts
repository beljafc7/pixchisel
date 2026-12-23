export const rasterFormats = [
  { value: "jpeg", label: "JPEG", extensions: ["jpg", "jpeg"] },
  { value: "png", label: "PNG", extensions: ["png"] },
  { value: "webp", label: "WebP", extensions: ["webp"] },
  { value: "bmp", label: "BMP", extensions: ["bmp"] },
  { value: "heic", label: "HEIC", importLabel: "HEIC/HEIF", extensions: ["heic", "heif"] },
  { value: "avif", label: "AVIF", extensions: ["avif"] },
  { value: "tiff", label: "TIFF", extensions: ["tif", "tiff"] },
  { value: "gif", label: "GIF", importLabel: "GIF (static)", extensions: ["gif"] },
  { value: "ico", label: "ICO", extensions: ["ico"] },
] as const;

export const imageFormats = [
  ...rasterFormats,
  { value: "svg", label: "SVG", importLabel: "SVG (Convert or Resize)", extensions: ["svg"] },
] as const;

export type RasterFormat = (typeof rasterFormats)[number]["value"];
export type SupportedImageFormat = (typeof imageFormats)[number]["value"];

export function isRasterFormat(value: unknown): value is RasterFormat {
  return rasterFormats.some((format) => format.value === value);
}

export function isSupportedImageFormat(value: unknown): value is SupportedImageFormat {
  return imageFormats.some((format) => format.value === value);
}

export interface ImageInspection {
  path: string;
  filename: string;
  extension: string;
  format: SupportedImageFormat;
  width: number;
  height: number;
  fileSizeBytes: number;
  requiresCopy?: boolean;
}

export type InspectImageErrorCode =
  | "fileNotFound"
  | "permissionDenied"
  | "readFailed"
  | "unsupportedFormat"
  | "invalidImage"
  | "invalidPath"
  | "internal";

export interface InspectImageError {
  code: InspectImageErrorCode;
  message: string;
}

export type ImageInspectionResult =
  | {
      status: "ready";
      image: ImageInspection;
    }
  | {
      status: "error";
      path: string;
      filename: string;
      extension: string;
      error: InspectImageError;
    };

export type ThumbnailErrorCode =
  | "fileNotFound"
  | "permissionDenied"
  | "decodeFailed"
  | "cacheUnavailable"
  | "writeFailed"
  | "invalidPath"
  | "internal";

export interface ThumbnailError {
  code: ThumbnailErrorCode;
  message: string;
}

export type ThumbnailResult =
  | {
      status: "ready";
      path: string;
      thumbnailPath: string;
      width: number;
      height: number;
    }
  | {
      status: "error";
      path: string;
      error: ThumbnailError;
    };
