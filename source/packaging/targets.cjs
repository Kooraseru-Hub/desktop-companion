"use strict";

// Canonical native target discovery, validation, matrix emission, and runner.
// Uses pinned AJV 2020 when target records exist; a hostless checkout needs no
// managed Node packages or native invocation.

const fs = require("node:fs");
const path = require("node:path");
const { execFileSync, spawnSync } = require("node:child_process");

const REPO_ROOT = path.resolve(__dirname, "../..");
const SCHEMA_FILE = path.join(__dirname, "target.schema.json");
const NODE_ARCH = { aarch64: "arm64", x86_64: "x64" };
const INTERPRETERS = new Set(["bash", "node", "lune", "lute", "python3", "cargo", "cmake"]);
const SAFE_SEGMENT = /^[a-z0-9][a-z0-9_-]*$/;

function lstat(file) {
  try {
    return fs.lstatSync(file);
  } catch (error) {
    if (error.code === "ENOENT") return null;
    throw error;
  }
}

function safeRelative(value, label) {
  if (typeof value !== "string" || !value.length || value.startsWith("/") || /[\\:\u0000\r\n]/.test(value))
    throw Error("Unsafe " + label + ": " + value);
  const parts = value.split("/");
  if (parts.some(segment => !segment || segment === "." || segment === ".."))
    throw Error("Unsafe " + label + ": " + value);
  return value;
}

function regularFile(root, relative, label) {
  safeRelative(relative, label);
  let cursor = root;
  for (const part of relative.split("/")) {
    cursor = path.join(cursor, part);
    const info = lstat(cursor);
    if (!info) throw Error("Missing " + label + ": " + relative);
    if (info.isSymbolicLink()) throw Error("Symlink rejected in " + label + ": " + relative);
  }
  if (!lstat(cursor).isFile()) throw Error("Expected regular file for " + label + ": " + relative);
  return cursor;
}

function checkNoGitlinksOrSymlinks(root) {
  if (!lstat(path.join(root, ".git"))) return;
  const result = spawnSync("git", ["ls-files", "--stage", "--", "hosts"], {
    cwd: root,
    encoding: "utf8",
  });
  if (result.status !== 0) return;
  for (const line of result.stdout.split(/\r?\n/)) {
    if (/^120000\s/.test(line) || /^160000\s/.test(line))
      throw Error("Tracked symlink or gitlink rejected under hosts/: " + line);
  }
}

function subdirectories(directory) {
  const info = lstat(directory);
  if (!info) return [];
  if (info.isSymbolicLink() || !info.isDirectory())
    throw Error("Expected regular directory: " + directory);
  return fs
    .readdirSync(directory, { withFileTypes: true })
    .filter(entry => {
      if (entry.isSymbolicLink())
        throw Error("Symlink rejected in host tree: " + path.join(directory, entry.name));
      return entry.isDirectory();
    })
    .map(entry => entry.name)
    .sort((a, b) => a.localeCompare(b, "en"));
}

function loadValidator() {
  const ajvPath = path.join(REPO_ROOT, "dependencies/managed/npm/node_modules/ajv/dist/2020.js");
  if (!fs.existsSync(ajvPath))
    throw Error("Missing pinned AJV 2020 validator at " + path.relative(REPO_ROOT, ajvPath) + "; run dependencyLoader");
  const Ajv2020 = require(ajvPath);
  const ajv = new Ajv2020({ strict: true, allErrors: true });
  const schema = JSON.parse(fs.readFileSync(SCHEMA_FILE, "utf8"));
  return ajv.compile(schema);
}

function validateCommand(root, argv, label) {
  if (!Array.isArray(argv) || !argv.length) throw Error("Invalid " + label + " command");
  for (const arg of argv) {
    if (typeof arg !== "string" || !arg.length || /[\u0000\r\n]/.test(arg))
      throw Error("Invalid argument in " + label + " command");
  }
  const program = argv[0];
  if (!INTERPRETERS.has(program))
    throw Error("Unsupported interpreter in " + label + " command: " + program);
  if (["bash", "node", "python3"].includes(program) && argv.length > 1 && !argv[1].startsWith("-")) {
    regularFile(root, argv[1], label + " script");
  }
  return argv;
}

function loadCachePlan(root, cache, policy) {
  if (cache === undefined) return { cache_paths: "", cache_key: "" };
  const cacheModule = path.join(REPO_ROOT, "dependencies/managed/packages/ci-packages/native/cache.cjs");
  if (!fs.existsSync(cacheModule))
    throw Error("Missing tools.ciPackages native cache helper; run dependencyLoader");
  return require(cacheModule).cachePlan(root, cache, policy);
}

function discover(root = process.cwd(), options = {}) {
  const includeCache = options.includeCache !== false;
  const legacyDir = path.join(root, "source/hosts");
  const legacyEntries = subdirectories(legacyDir);
  const hostsDir = path.join(root, "hosts");
  const osEntries = subdirectories(hostsDir);

  const found = [];
  for (const osName of osEntries) {
    if (!SAFE_SEGMENT.test(osName)) throw Error("Invalid host OS directory: " + osName);
    const targetsDir = path.join(hostsDir, osName, "targets");
    for (const arch of subdirectories(targetsDir)) {
      if (!SAFE_SEGMENT.test(arch)) throw Error("Invalid target architecture directory: " + arch);
      const manifestRel = "hosts/" + osName + "/targets/" + arch + "/target.json";
      const manifestInfo = lstat(path.join(root, manifestRel));
      if (!manifestInfo) continue;
      if (manifestInfo.isSymbolicLink() || !manifestInfo.isFile())
        throw Error("Target manifest must be a regular file: " + manifestRel);
      found.push({ os: osName, architecture: arch, policy: manifestRel });
    }
  }

  if (found.length && legacyEntries.length)
    throw Error("Conflicting legacy source/hosts/ and canonical hosts/*/targets/*/target.json layouts");
  if (!found.length) return [];

  checkNoGitlinksOrSymlinks(root);
  const validate = loadValidator();
  const seenIds = new Set();
  const seenArtifacts = new Set();
  const records = [];

  for (const item of found) {
    const file = regularFile(root, item.policy, "target manifest");
    const doc = JSON.parse(fs.readFileSync(file, "utf8"));
    if (!validate(doc)) {
      const detail = (validate.errors || []).map(e => (e.instancePath || "/") + " " + e.message).join("; ");
      throw Error("Invalid target manifest " + item.policy + ": " + detail);
    }
    if (!Object.hasOwn(NODE_ARCH, item.architecture))
      throw Error("Unsupported target architecture: " + item.architecture + " (" + item.policy + ")");

    const id = item.os + "-" + item.architecture;
    const ownerPrefix = "hosts/" + item.os + "/";
    if (!doc.runtime.entry.startsWith(ownerPrefix))
      throw Error("Runtime entry escapes host owner " + ownerPrefix + ": " + doc.runtime.entry);
    regularFile(root, doc.runtime.entry, "runtime entry");
    if (doc.runtime.linkPolicy) {
      if (!doc.runtime.linkPolicy.startsWith(ownerPrefix))
        throw Error("Link policy escapes host owner " + ownerPrefix + ": " + doc.runtime.linkPolicy);
      regularFile(root, doc.runtime.linkPolicy, "link policy");
    }

    const aliases = new Set([id]);
    for (const alias of doc.aliases || []) {
      const normalized = alias.toLowerCase();
      if (seenIds.has(normalized) || aliases.has(normalized))
        throw Error("Duplicate target identity or alias: " + alias);
      aliases.add(normalized);
    }
    if (seenIds.has(id)) throw Error("Duplicate target identity: " + id);

    let nativeBuild = null;
    if (doc.nativeBuild !== null) {
      const nb = doc.nativeBuild;
      const releaseId = nb.releaseId;
      if (releaseId === "hostless")
        throw Error("Reserved releaseId 'hostless': " + item.policy);
      const releaseKey = releaseId.toLowerCase();
      if (seenIds.has(releaseKey))
        throw Error("Duplicate releaseId or alias: " + releaseId);
      aliases.add(releaseKey);

      const artifact = safeRelative(nb.artifact, "artifact path");
      if (!artifact.startsWith("build/artifacts/application/") || [".", ".."].includes(path.posix.basename(artifact)))
        throw Error("Artifact must be inside build/artifacts/application/: " + artifact);
      if (seenArtifacts.has(artifact))
        throw Error("Duplicate artifact path: " + artifact);
      seenArtifacts.add(artifact);

      if (nb.diagnostics) {
        const diag = safeRelative(nb.diagnostics, "diagnostics path");
        if (!diag.startsWith("build/temp/"))
          throw Error("Diagnostics must be inside build/temp/: " + diag);
      }

      const prepare = validateCommand(root, nb.prepare, "prepare");
      const build = validateCommand(root, nb.build, "build");
      const test = validateCommand(root, nb.test, "test");
      const cache = includeCache ? loadCachePlan(root, nb.cache, item.policy) : { cache_paths: "", cache_key: "" };

      nativeBuild = {
        id: releaseId,
        target: id,
        architecture: item.architecture,
        node_arch: NODE_ARCH[item.architecture],
        runner: nb.runner,
        runner_variable: nb.runnerVariable || "",
        container_platform: nb.containerPlatform || "",
        policy: item.policy,
        artifact,
        file: path.posix.basename(artifact),
        benchmark: nb.benchmark === true,
        diagnostics: nb.diagnostics || "",
        prepare,
        build,
        test,
        ...cache,
      };
    }

    for (const key of aliases) seenIds.add(key);
    records.push({
      id,
      os: item.os,
      architecture: item.architecture,
      aliases: [...aliases].sort((a, b) => a.localeCompare(b, "en")),
      policy: item.policy,
      runtime: doc.runtime,
      nativeBuild,
    });
  }

  return records.sort((a, b) => a.id.localeCompare(b.id, "en"));
}

function matrix(root = process.cwd(), options = {}) {
  return discover(root, options)
    .filter(record => record.nativeBuild !== null)
    .map(record => {
      const nb = record.nativeBuild;
      return {
        id: nb.id,
        target: nb.target,
        architecture: nb.architecture,
        runner: nb.runner,
        runner_variable: nb.runner_variable,
        policy: nb.policy,
        artifact: nb.artifact,
        benchmark: nb.benchmark,
        diagnostics: nb.diagnostics,
        cache_paths: nb.cache_paths,
        cache_key: nb.cache_key,
      };
    })
    .sort((a, b) => a.id.localeCompare(b.id, "en"));
}

function select(records, selector) {
  const normalized = String(selector || "").toLowerCase();
  const match = records.find(r => r.aliases.includes(normalized) || r.id === normalized);
  if (!match) throw Error("Unknown target: " + selector);
  if (!match.nativeBuild) throw Error("Target has no native build declaration: " + selector);
  return match.nativeBuild;
}

function runOperation(root, selector, operation, env = process.env) {
  if (!["prepare", "build", "test"].includes(operation))
    throw Error("Operation must be prepare, build, or test");
  const target = select(discover(root, { includeCache: false }), selector);
  const [program, ...args] = target[operation];
  const childEnv = {
    ...env,
    CI_BUILD_TARGET: target.target,
    CI_HOST_TARGET: env.CI_HOST_TARGET || target.id,
    CI_HOST_ARCHITECTURE: target.architecture,
    CI_HOST_POLICY: target.policy,
    CI_HOST_ARTIFACT: target.artifact,
    CI_HOST_FILE: target.file,
    CI_HOST_BENCHMARK: env.CI_HOST_BENCHMARK || "build/native-benchmark",
    CI_CONTAINER_PLATFORM: target.container_platform,
  };
  const result = spawnSync(program, args, { cwd: root, env: childEnv, stdio: "inherit", shell: false });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status || 1);
}

function main(argv = process.argv.slice(2)) {
  const [command, ...rest] = argv;
  if (command === "list") {
    const out = discover(process.cwd(), { includeCache: false }).map(({ id, os, architecture, aliases, policy, runtime, nativeBuild }) => ({
      id,
      os,
      architecture,
      aliases,
      policy,
      runtime,
      nativeBuild: nativeBuild !== null,
    }));
    process.stdout.write(JSON.stringify(out, null, 2) + "\n");
    return;
  }
  if (command === "matrix") {
    process.stdout.write(JSON.stringify(matrix(process.cwd())) + "\n");
    return;
  }
  if (command === "run") {
    if (rest[0] !== "--target" || !rest[1] || !rest[2] || rest.length !== 3)
      throw Error("Usage: targets.cjs run --target <id> <prepare|build|test>");
    runOperation(process.cwd(), rest[1], rest[2]);
    return;
  }
  throw Error("Usage: targets.cjs <list|matrix|run --target <id> <prepare|build|test>>");
}

module.exports = { discover, matrix, select, runOperation };
if (require.main === module) {
  try {
    main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}
