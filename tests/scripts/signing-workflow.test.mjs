import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { parse } from "yaml";
const workflow = parse(
  await readFile(
    new URL("../../.github/workflows/windows-signpath.yml", import.meta.url),
    "utf8",
  ),
);
test("la signature ne démarre que manuellement et reste désactivée par défaut", () => {
  assert.deepEqual(Object.keys(workflow.on).sort(), [
    "push",
    "workflow_dispatch",
  ]);
  assert.deepEqual(workflow.on.push.branches, ["main", "feat/sans-binaires-externes"]);
  assert.equal(workflow.on.workflow_dispatch.inputs.sign.default, false);
  assert.deepEqual(workflow.permissions, { contents: "read", actions: "read" });
  assert.equal(workflow.jobs.windows["runs-on"], "windows-2025");
  assert.equal(
    workflow.jobs.windows.if,
    "github.repository == 'raphaelmounirpro-creator/Audio-Forge' && (github.ref == 'refs/heads/main' || github.event_name == 'push')",
  );
  for (const step of workflow.jobs.windows.steps.filter((step) => step.uses))
    assert.match(step.uses, /@[a-f0-9]{40}$/);
  for (const step of workflow.jobs.windows.steps.filter((step) =>
    step.uses?.startsWith("actions/upload-artifact@"),
  ))
    assert.equal(
      step.if,
      "github.event_name == 'workflow_dispatch' && inputs.sign",
    );
});
test("le programme est signé avant NSIS et sa signature préservée pendant le packaging", () => {
  const steps = workflow.jobs.windows.steps;
  const signers = steps
    .map((step, index) => ({ step, index }))
    .filter(({ step }) => step.uses?.startsWith("signpath/"));
  assert.equal(signers.length, 2);
  const bundle = steps.findIndex((step) =>
    step.run?.includes("bundle --bundles nsis"),
  );
  assert.ok(signers[0].index < bundle && bundle < signers[1].index);
  assert.match(steps[bundle].run, /--no-binary-patching/);
  for (const { step } of signers) {
    assert.equal(
      step.if,
      "github.event_name == 'workflow_dispatch' && inputs.sign",
    );
    assert.match(step.with.parameters, /version:/);
    assert.equal(step.with["wait-for-completion"], true);
  }
  assert.equal(
    steps.find((step) => step.id === "unsigned-app").with.path,
    "src-tauri/target/release/audioforge.exe",
  );
});

test("le brouillon joint uniquement l’installateur signé et son empreinte", () => {
  const draft = workflow.jobs["release-draft"];
  assert.equal(draft.needs, "windows");
  assert.equal(
    draft.if,
    "github.event_name == 'workflow_dispatch' && inputs.sign && github.ref == 'refs/heads/main'",
  );
  assert.deepEqual(draft.permissions, { actions: "read", contents: "write" });
  const windowsSteps = workflow.jobs.windows.steps;
  const check = windowsSteps.findIndex((step) => step.run === "npm run release:check");
  const review = windowsSteps.findIndex((step) => step.with?.name === "AudioForge-signed-review");
  assert.ok(check >= 0 && check < review);
  assert.match(windowsSteps[review - 1].run, /verify-code-signature\.mjs/);
  assert.match(draft.steps[0].run, /gh run download .*--name AudioForge-signed-review/);
  assert.match(draft.steps[0].run, /\[\[ "\$actual" == "\$expected" \]\]/);
  assert.match(draft.steps[0].run, /gh release create "\$tag" "\$installer" SHA256SUMS\.txt/);
  assert.match(draft.steps[0].run, /--draft --target "\$GITHUB_SHA"/);
});
