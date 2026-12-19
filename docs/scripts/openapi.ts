import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";

const docs = join(import.meta.dirname, "..");
const root = join(docs, "..");
const schema = join(root, "target/openapi/trakkin.openapi.json");

execFileSync("cargo", ["run", "--quiet", "--locked", "--bin", "export_openapi", "--", schema], {
  cwd: join(root, "backend"),
  stdio: "inherit",
});
mkdirSync(join(docs, "public"), { recursive: true });
copyFileSync(schema, join(docs, "public/openapi.json"));
