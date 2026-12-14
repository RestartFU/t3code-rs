import sys

from PIL import Image, ImageChops, ImageDraw

TILE = 16


def boxes(diff, threshold):
    width, height = diff.size
    cols, rows = width // TILE, height // TILE
    hot = set()
    for row in range(rows):
        for col in range(cols):
            tile = diff.crop((col * TILE, row * TILE, (col + 1) * TILE, (row + 1) * TILE))
            histogram = tile.histogram()
            changed = sum(histogram[threshold:])
            if changed > TILE:
                hot.add((col, row))
    seen = set()
    found = []
    for start in sorted(hot):
        if start in seen:
            continue
        stack = [start]
        seen.add(start)
        x0 = x1 = start[0]
        y0 = y1 = start[1]
        while stack:
            col, row = stack.pop()
            x0, x1, y0, y1 = min(x0, col), max(x1, col), min(y0, row), max(y1, row)
            for dc in (-1, 0, 1):
                for dr in (-1, 0, 1):
                    near = (col + dc, row + dr)
                    if near in hot and near not in seen:
                        seen.add(near)
                        stack.append(near)
        found.append((x0 * TILE, y0 * TILE, (x1 + 1) * TILE, (y1 + 1) * TILE))
    return found


def main():
    upstream_path, desktop_path, out_path = sys.argv[1:4]
    upstream = Image.open(upstream_path).convert("RGB")
    desktop = Image.open(desktop_path).convert("RGB")
    if desktop.size != upstream.size:
        desktop = desktop.resize(upstream.size)
    diff = ImageChops.difference(upstream, desktop).convert("L")
    regions = boxes(diff, 40)
    width, height = upstream.size
    sheet = Image.new("RGB", (width * 3, height), "white")
    sheet.paste(upstream, (0, 0))
    sheet.paste(desktop, (width, 0))
    heat = Image.merge("RGB", (diff.point(lambda v: min(255, v * 4)), diff.point(lambda _: 0), diff.point(lambda _: 0)))
    sheet.paste(heat, (width * 2, 0))
    draw = ImageDraw.Draw(sheet)
    for x0, y0, x1, y1 in regions:
        for offset in (0, width, width * 2):
            draw.rectangle((x0 + offset, y0, x1 + offset, y1), outline=(0, 160, 255), width=3)
    sheet.save(out_path)
    total = sum(diff.histogram()[40:])
    print(f"{len(regions)} regions, {total} pixels differ")
    for region in regions:
        print("region", tuple(v // 2 for v in region))


if __name__ == "__main__":
    main()
