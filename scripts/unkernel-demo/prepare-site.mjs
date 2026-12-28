// Assemble the GitHub Pages artifact: copy the built WebUI demo, copy the
// content-addressed demo image and unkernel kernel wasm, write demo.json,
// and create GitHub Pages SPA fallbacks.
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const distDir = resolve(process.env.DIST_DIR ?? "");
const imageFile = resolve(process.env.IMAGE_FILE ?? "");
const kernelFile = resolve(process.env.KERNEL_FILE ?? "");
if (!distDir || !existsSync(join(distDir, "demo.html"))) throw new Error("DIST_DIR must contain demo.html");
if (!imageFile || !existsSync(imageFile)) throw new Error(`IMAGE_FILE missing: ${imageFile}`);
if (!kernelFile || !existsSync(kernelFile)) throw new Error(`KERNEL_FILE missing: ${kernelFile}`);

const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");
const imageHash = sha256(imageFile);
const kernelHash = sha256(kernelFile);
const demoDir = join(distDir, "demo");
mkdirSync(demoDir, { recursive: true });

const imageName = `r3panel-demo-${imageHash.slice(0, 16)}.erofs`;
const kernelName = `unkernel-${kernelHash.slice(0, 16)}.wasm`;
copyFileSync(imageFile, join(demoDir, imageName));
copyFileSync(kernelFile, join(demoDir, kernelName));

// GitHub Pages SPA fallbacks: both root and /r3panel/... deep links serve the
// same base-aware loader document.
const demoHtml = readFileSync(join(distDir, "demo.html"), "utf8");
writeFileSync(join(distDir, "index.html"), demoHtml);
writeFileSync(join(distDir, "404.html"), demoHtml);
writeFileSync(join(distDir, ".nojekyll"), "");

const manifest = {
  version: 1,
  builtAt: new Date().toISOString(),
  image: { url: `demo/${imageName}`, size: statSync(imageFile).size, sha256: imageHash },
  kernel: `demo/${kernelName}`,
  kernelSize: statSync(kernelFile).size,
  memoryMiB: 2048,
  accounts: {
    root: { username: "siteadmin", password: "DemoPassword12345!" },
    user: { username: "demo", password: "DemoPassword12345!" },
  },
};
writeFileSync(join(distDir, "demo.json"), JSON.stringify(manifest, null, 2) + "\n");

// Keep the site small: the un-hashed entry HTML is a build artifact only.
for (const name of ["demo.html", "demo.json"]) {
  if (!existsSync(join(distDir, name))) throw new Error(`missing built file ${name}`);
}
rmSync(join(distDir, "demo.html"), { force: true });
console.log(JSON.stringify({ manifest, imageSize: statSync(join(demoDir, imageName)).size }, null, 2));
