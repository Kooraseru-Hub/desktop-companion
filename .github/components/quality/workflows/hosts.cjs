"use strict";

const fs = require("node:fs");
const path = require("node:path");
const native = require("./native-contract.cjs");
const ROOT = path.resolve(__dirname, "../../../..");

// This consumer has no legacy cross-build contracts. An incomplete declaration
// must fail, not silently turn into a hostless consumer.
function matrix(root = ROOT) {
  const directory = path.join(root, "source/hosts");
  if (fs.existsSync(directory)) {
    for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
      if (entry.isSymbolicLink()) throw Error("Host entries cannot be symlinks: " + entry.name);
      if (entry.isDirectory() && !fs.existsSync(path.join(directory, entry.name, "ci.json")))
        throw Error("Incomplete host contract: " + entry.name);
    }
  }
  return native.matrix(root);
}

module.exports = { matrix };
if (require.main === module) process.stdout.write(JSON.stringify(matrix()) + "\n");
