import fs from "fs";
import path from "path";
import { createRequire } from "module";
import { fileURLToPath } from "url";

const require = createRequire(import.meta.url);

export async function extractDocumentText(filePath) {
  const ext = path.extname(filePath).toLowerCase();
  if ([".txt", ".md", ".markdown", ".json", ".log", ".yaml", ".yml", ".xml", ".html"].includes(ext)) {
    return fs.readFileSync(filePath, "utf8");
  }
  if (ext === ".csv" || ext === ".xlsx" || ext === ".xls") {
    const xlsx = require("xlsx");
    const wb = xlsx.readFile(filePath, { raw: false });
    const parts = [];
    for (const sheetName of wb.SheetNames || []) {
      const sheet = wb.Sheets[sheetName];
      const rows = xlsx.utils.sheet_to_json(sheet, { header: 1, defval: "", raw: false });
      if (!rows.length) continue;
      const headers = rows[0].map((v) => String(v ?? "").replace(/\s+/g, " ").trim());
      const body = rows
        .slice(1)
        .filter((r) => r.some((c) => String(c ?? "").trim()))
        .map((r, idx) => {
          const fields = headers
            .map((h, i) => {
              const val = String(r[i] ?? "").replace(/\s+/g, " ").trim();
              return val ? `${h || `Col ${i + 1}`}: ${val}` : null;
            })
            .filter(Boolean);
          return `Row ${idx + 1}\n${fields.join("\n")}`;
        })
        .join("\n\n");
      if (body) parts.push(`[Sheet: ${sheetName}]\n${body}`);
    }
    return parts.join("\n\n");
  }
  if (ext === ".docx") {
    const mammoth = require("mammoth");
    const res = await mammoth.extractRawText({ path: filePath });
    return res.value || "";
  }
  if (ext === ".pdf") {
    const pdfParse = require("pdf-parse");
    const buf = fs.readFileSync(filePath);
    const res = await pdfParse(buf);
    return res.text || "";
  }
  throw new Error(`Unsupported file format: ${ext}`);
}

// CLI mode: node parse-doc.mjs <filePath>
if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  const target = process.argv[2];
  if (!target) {
    process.stderr.write("Missing file path\n");
    process.exit(1);
  }
  extractDocumentText(target)
    .then((text) => {
      process.stdout.write(JSON.stringify({ ok: true, text }));
    })
    .catch((err) => {
      process.stdout.write(JSON.stringify({ ok: false, error: err?.message || String(err) }));
      process.exit(1);
    });
}
