"use strict";
const fs = require("node:fs");
const path = require("node:path");
const { configBase, entry } = require("./config-path.cjs");

const ROOT = path.resolve(__dirname, "../../../..");
const relocated = {
  pages: "pages/main.schema.json",
  navigation: "pages/navigation.schema.json",
  roblox: "roblox/roblox.schema.json",
  devforum: "devforum/schemas/devforum.schema.json",
  "devforum-seed": "devforum/schemas/devforum-seed.schema.json",
};

function readJson(file) {
  try { return JSON.parse(fs.readFileSync(file, "utf8")); }
  catch (error) { throw Error(file + ": " + error.message, { cause: error }); }
}

function recordNames(directory) {
  return fs.readdirSync(directory).filter(name => name.endsWith(".json") && !name.endsWith(".schema.json")).sort();
}

function validate(root = ROOT, documentation = true) {
  const base = configBase(root);
  const Ajv = require(path.join(ROOT, "dependencies/managed/npm/node_modules/ajv/dist/2020")).default;
  const ajv = new Ajv({ strict: true, strictRequired: false, allErrors: true });
  const compiled = new Map(), destinations = new Set();
  const schemaPath = kind => base === "config" ? "schemas/publishing/" + kind + ".schema.json"
    : base + "/publishing/" + relocated[kind];

  function validateRecord(file, kind) {
    const config = readJson(entry(root, file, "file"));
    const schema = schemaPath(kind);
    const expected = path.posix.relative(path.posix.dirname(file), schema);
    if (config?.$schema !== expected && config?.$schema !== "./" + expected)
      throw Error(file + ": expected $schema " + expected);
    if (!compiled.has(kind)) compiled.set(kind, ajv.compile(readJson(entry(root, schema, "file"))));
    const check = compiled.get(kind);
    if (!check(config)) throw Error(file + ": " + ajv.errorsText(check.errors, { separator: "; " }));
    return config;
  }

  const pagesFile = base + "/publishing/pages/main.json";
  if (entry(root, pagesFile, "file", !documentation)) {
    const page = validateRecord(pagesFile, "pages");
    entry(root, page.directory, "directory");
    entry(root, page.images, "directory");
    entry(root, page.theme, "file");
    validateRecord(page.navigation, "navigation");
  }
  for (const publisher of ["devforum", "roblox"]) {
    const prefix = base + "/publishing/" + publisher;
    const directory = entry(root, prefix, "directory", true);
    if (!directory) continue;
    for (const name of recordNames(directory)) {
      const allowed = publisher === "devforum" ? /^[a-z][a-z0-9_-]*(?:\.seed)?\.json$/ : /^[a-z][a-z0-9_-]*\.json$/;
      if (!allowed.test(name)) throw Error("Invalid configuration filename: " + name);
      const kind = name.endsWith(".seed.json") ? "devforum-seed" : publisher;
      const file = prefix + "/" + name;
      const config = validateRecord(file, kind);
      if (config.enabled === false || kind === "devforum-seed") continue;
      if (kind === "devforum") {
        entry(root, config.content + "/topic.md", "file");
        if (config.destination) {
          if (!Number.isSafeInteger(config.destination.topicId) || !Number.isSafeInteger(config.destination.postId))
            throw Error(file + ": unsafe topic identifier");
          const key = "devforum:" + config.destination.topicId;
          if (destinations.has(key)) throw Error(file + ": duplicate topic");
          destinations.add(key);
        }
      } else {
        // The model reader accepts a source file or source tree.
        const source = entry(root, config.source, undefined, false);
        const type = fs.lstatSync(source);
        if (!type.isFile() && !type.isDirectory()) throw Error(file + ": invalid source type");
        if (config.assetId !== null) {
          if (BigInt(config.assetId) > BigInt(Number.MAX_SAFE_INTEGER))
            throw Error(file + ": asset ID outside current publisher range");
          const key = "roblox:" + config.assetId;
          if (destinations.has(key)) throw Error(file + ": duplicate asset");
          destinations.add(key);
        }
      }
    }
  }
}
if (require.main === module) {
  try {
    validate(ROOT, process.env.CI_DOCUMENTATION !== "false");
    console.log("Publication configuration validated");
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
module.exports = { validate, recordNames };
