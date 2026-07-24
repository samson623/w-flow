const expected = process.argv[2];
if (process.platform !== expected) {
  console.error(`This release command requires ${expected}; current platform is ${process.platform}.`);
  process.exit(1);
}

