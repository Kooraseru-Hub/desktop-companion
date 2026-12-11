"use strict";
// Desktop Companion hosts opt into the shared native command contract.
const { matrix } = require("./native-contract.cjs");
module.exports = { matrix };
if (require.main === module) process.stdout.write(JSON.stringify(matrix()) + "\n");
