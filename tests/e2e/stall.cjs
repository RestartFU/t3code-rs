"use strict";

process.on("SIGUSR2", () => {
  const until = Date.now() + Number(process.env.T3CODE_TEST_STALL_MS ?? 15_000);
  while (Date.now() < until) {}
});
