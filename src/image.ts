import sharp from "sharp";

const MAX_PAGE_PIXELS = 40_000_000;

export async function decodePage(
  bytes: Buffer,
): Promise<{ data: Buffer; width: number; height: number }> {
  try {
    const { data, info } = await sharp(bytes, {
      limitInputPixels: MAX_PAGE_PIXELS,
      autoOrient: true,
      page: 0,
      pages: 1,
    })
      .toColourspace("srgb")
      .ensureAlpha()
      .raw({ depth: "uchar" })
      .toBuffer({ resolveWithObject: true });

    if (info.channels !== 4) {
      throw new Error("图像无法转换为 RGBA");
    }

    return { data, width: info.width, height: info.height };
  } catch (cause) {
    const message =
      cause instanceof Error && cause.message === "Input image exceeds pixel limit"
        ? "页面图像超过像素上限"
        : "页面图像解码失败";
    throw new Error(message, { cause });
  }
}

export function pageCrop(
  width: number,
  height: number,
  aspect: number,
  mode: "fit" | "width",
  zoom: number,
  x: number,
  y: number,
): { left: number; top: number; width: number; height: number } {
  if (!Number.isSafeInteger(width) || width < 1 || !Number.isSafeInteger(height) || height < 1) {
    throw new RangeError("页面宽高必须为正整数");
  }
  if (!Number.isFinite(aspect) || aspect <= 0 || !Number.isFinite(zoom) || zoom < 1) {
    throw new RangeError("视口宽高比必须为正数，缩放倍率必须大于或等于 1");
  }
  if (!(x >= 0 && x <= 1 && y >= 0 && y <= 1)) {
    throw new RangeError("滚动位置必须在 0 到 1 之间");
  }

  // 先按模式确定基准缩放，再将视口换算为源图像素。
  const fitByHeight = mode === "fit" && width / height < aspect;
  const zoomedWidth = width / zoom;
  const visibleHeight = fitByHeight ? height / zoom : zoomedWidth / aspect;
  const visibleWidth = fitByHeight ? visibleHeight * aspect : zoomedWidth;
  const cropWidth = Math.max(1, Math.min(width, Math.round(visibleWidth)));
  const cropHeight = Math.max(1, Math.min(height, Math.round(visibleHeight)));

  return {
    left: Math.round((width - cropWidth) * x),
    top: Math.round((height - cropHeight) * y),
    width: cropWidth,
    height: cropHeight,
  };
}
