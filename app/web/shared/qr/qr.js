// A QR code, `rows` of "1" and "0", drawn on a canvas 220 px wide
"use strict";

export function drawQr(canvas, rows) {
  const scale = window.devicePixelRatio || 1;
  canvas.width = canvas.height = Math.round(220 * scale);
  const n = rows.length + 2;
  const cell = canvas.width / n;
  const g = canvas.getContext("2d");
  g.fillStyle = "#fff";
  g.fillRect(0, 0, canvas.width, canvas.height);
  g.fillStyle = "#16304F";
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length; x++) {
      if (row[x] === "1") g.fillRect(Math.floor((x + 1) * cell), Math.floor((y + 1) * cell), Math.ceil(cell), Math.ceil(cell));
    }
  });
}
