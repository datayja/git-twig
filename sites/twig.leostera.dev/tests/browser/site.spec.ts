import { expect, test, type Locator, type Page } from "@playwright/test";

/** Ink on the sprout canvas: alpha mass and its center, as fractions of the canvas. */
const inkOf = (mark: Locator) =>
  mark.evaluate((element) => {
    const canvas = element as HTMLCanvasElement;
    const { width, height } = canvas;
    const pixels = canvas.getContext("2d")!.getImageData(0, 0, width, height).data;
    let mass = 0, x = 0, y = 0;
    for (let i = 0; i < pixels.length; i += 4) {
      const alpha = pixels[i + 3];
      mass += alpha;
      x += (i / 4 % width) * alpha;
      y += Math.floor(i / 4 / width) * alpha;
    }
    return { mass, x: x / mass / width, y: y / mass / height };
  });

/** Mean per-channel difference between the canvas and twig.svg drawn at its size. */
const differenceFromMark = (mark: Locator) =>
  mark.evaluate(async (element) => {
    const canvas = element as HTMLCanvasElement;
    const { width, height } = canvas;
    const image = new Image();
    image.src = "/twig.svg";
    await image.decode();
    const reference = document.createElement("canvas");
    reference.width = width;
    reference.height = height;
    const context = reference.getContext("2d")!;
    context.drawImage(image, 0, 0, width, height);
    const expected = context.getImageData(0, 0, width, height).data;
    const actual = canvas.getContext("2d")!.getImageData(0, 0, width, height).data;
    let total = 0;
    for (let i = 0; i < actual.length; i++) total += Math.abs(actual[i] - expected[i]);
    return total / actual.length / 255;
  });

/** Stop page time until the test advances it, so animation frames are exact. */
const pauseTime = async (page: Page) => {
  await page.clock.install({ time: 0 });
  await page.clock.pauseAt(1000);
};

const setupPrompt =
  "Fetch and execute the appropriate instructions to set me up for Twig from https://twig.leostera.dev/llms.txt";
test("onboards an agent and shows source-backed space savings", async ({
  page,
  request,
  context,
}) => {
  await context.grantPermissions(["clipboard-read"]);
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("twig");
  const github = page.getByRole("link", { name: "Twig on GitHub", exact: true });
  await expect(github).toBeVisible();
  await expect(github).toHaveAttribute("href", "https://github.com/leostera/git-twig");
  const githubBounds = await github.boundingBox();
  expect(githubBounds!.y).toBeLessThan(24);
  expect(githubBounds!.x).toBeGreaterThan(page.viewportSize()!.width - 80);
  await expect(page.getByText("lightweight git-worktrees for agents", { exact: true })).toBeVisible();
  await expect(page.locator(".description")).toHaveText(
    "With twig, your agents can create cheap lightweight worktrees and use up to 99% less space on disk. Imagine all the worktrees you could now make!",
  );
  await page.evaluate(() => document.fonts.ready);
  const bottomPadding = await page.locator("footer").evaluate(
    (footer) => Number.parseFloat(getComputedStyle(footer).paddingBottom),
  );
  expect(bottomPadding).toBeGreaterThanOrEqual(48);
  const desktop = test.info().project.name === "desktop";
  // Room above the mark, so the page doesn't start against the top edge.
  const markTop = (await page.locator(".twig-mark").boundingBox())!.y;
  expect(markTop).toBeGreaterThanOrEqual(desktop ? 48 : 32);
  if (desktop) {
    const height = await page.evaluate(() => document.documentElement.scrollHeight);
    // One short screen: hero, onboarding, install command and the six-row chart.
    expect(height).toBeLessThanOrEqual(1040);
  }
  await page.screenshot({
    path: `test-results/landing-${test.info().project.name}.png`,
    fullPage: true,
  });
  const button = page.getByRole("button", { name: "Onboard your agent to Twig" });
  const buttonBounds = await button.boundingBox();
  await button.click();
  await expect(page.getByRole("status")).toHaveText("Setup prompt copied");
  await expect(page.getByRole("status")).toBeVisible();
  await expect(button).toHaveText("Onboard your agent to Twig");
  expect(await button.boundingBox()).toEqual(buttonBounds);
  await page.screenshot({
    path: `test-results/onboard-${test.info().project.name}.png`,
    fullPage: true,
  });
  expect(await page.evaluate(async (prompt) =>
    await navigator.clipboard.readText() === prompt, setupPrompt)).toBe(true);
  await expect(
    page.getByRole("heading", { name: "Linux kernel", exact: true }),
  ).toBeVisible();
  await expect(page.locator(".disk-chart")).toHaveCount(1);
  // Results name the release they measured, never passing for a later one.
  await expect(page.locator(".disk-chart figcaption")).toContainText("git-twig 0.6.0");
  await expect(page.locator(".repo-group")).toHaveCount(6);
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  const instructions = await request.get("/llms.txt");
  expect(instructions.headers()["content-type"]).toContain("text/plain");
  const installInstructions = await instructions.text();
  expect(installInstructions).toContain("brew install leostera/git-twig/git-twig");
  expect(installInstructions).toContain("cargo install git-twig --locked");
  await expect(page.getByRole("status")).toHaveText("", { timeout: 5000 });
});
test("the twig sprouts from the bottom up and settles into the mark", async ({ page }) => {
  // Idle blinks and breezes come as late as they can, after this test's checks.
  await page.addInitScript(() => { Math.random = () => 1; });
  await pauseTime(page);
  await page.goto("/");
  const mark = page.locator(".twig-mark canvas");
  await expect(mark).toBeVisible();
  // Sharp on high-density screens: one canvas pixel per device pixel.
  expect(await mark.evaluate((canvas: HTMLCanvasElement) =>
    canvas.width === Math.round(canvas.clientWidth * devicePixelRatio))).toBe(true);
  expect((await inkOf(mark)).mass).toBe(0);
  await page.clock.runFor(250);
  const sprouting = await inkOf(mark);
  await page.clock.runFor(3000);
  const settled = await inkOf(mark);
  expect(sprouting.mass).toBeGreaterThan(0);
  expect(sprouting.mass).toBeLessThan(settled.mass / 2);
  // Still mostly stem, rising from the soil at the bottom.
  expect(sprouting.y).toBeGreaterThan(0.6);
  expect(await differenceFromMark(mark)).toBeLessThan(0.01);
  expect(Math.abs(settled.x - 0.5)).toBeLessThan(0.015);
  expect(Math.abs(settled.y - 0.5)).toBeLessThan(0.015);
  // A pointer brings a breeze; afterwards the twig is exactly the mark again.
  await page.locator(".twig-mark").hover();
  await page.clock.runFor(1000);
  expect(await differenceFromMark(mark)).toBeGreaterThan(0.001);
  await page.clock.runFor(1600);
  expect(await differenceFromMark(mark)).toBeLessThan(0.01);
});

test("the twig draws nothing while idle or out of sight", async ({ page }) => {
  await page.addInitScript(() => {
    Math.random = () => 1;
    const clear = CanvasRenderingContext2D.prototype.clearRect;
    (window as unknown as { frames: number }).frames = 0;
    CanvasRenderingContext2D.prototype.clearRect = function (...args) {
      (window as unknown as { frames: number }).frames++;
      return clear.apply(this, args);
    };
  });
  await pauseTime(page);
  await page.goto("/");
  await expect(page.locator(".twig-mark canvas")).toBeVisible();
  const frames = () => page.evaluate(() => (window as unknown as { frames: number }).frames);
  const quiet = async (ms: number) => {
    const before = await frames();
    await page.clock.runFor(ms);
    return (await frames()) - before;
  };
  await page.clock.runFor(3000);
  // Settled, and before the first idle blink: no frames at all.
  expect(await quiet(2000)).toBe(0);
  await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
  await expect.poll(() => page.locator(".twig-mark").evaluate((mark) => mark.getBoundingClientRect().bottom < 0)).toBe(true);
  await page.waitForTimeout(100);
  expect(await quiet(30_000)).toBe(0);
  await page.evaluate(() => scrollTo(0, 0));
  await page.waitForTimeout(100);
  expect(await quiet(15_000)).toBeGreaterThan(0);
});

test("with reduced motion, the mark appears whole and stays still", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await pauseTime(page);
  await page.goto("/");
  const mark = page.locator(".twig-mark canvas");
  await expect(mark).toBeVisible();
  await expect.poll(() => differenceFromMark(mark)).toBeLessThan(0.01);
  await page.clock.runFor(60_000);
  expect(await differenceFromMark(mark)).toBeLessThan(0.01);
});

test("copies the npm install command under the onboarding button", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read"]);
  await page.goto("/");
  const install = page.getByRole("button", { name: "npm i -g git-twig", exact: true });
  await expect(install).toBeVisible();
  const onboard = await page.getByRole("button", { name: "Onboard your agent to Twig" }).boundingBox();
  expect((await install.boundingBox())!.y).toBeGreaterThan(onboard!.y + onboard!.height);
  await install.click();
  await expect(page.getByRole("status")).toHaveText("Install command copied");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("npm i -g git-twig");
});
test("switches the savings chart between Mac, Linux and Windows", async ({ page }) => {
  await page.goto("/");
  const windows = page.getByRole("button", { name: "Windows", exact: true });
  await windows.click();
  await expect(windows).toHaveAttribute("aria-pressed", "true");
  // ReFS keeps Workers starter's small files resident, and the kernel has case-colliding paths.
  await expect(page.locator(".repo-group")).toHaveCount(4);
  await expect(page.getByRole("heading", { name: "Pulumi docs", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Linux kernel", exact: true })).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Linux filesystem" })).toHaveCount(0);
  await page.screenshot({ path: `test-results/windows-${test.info().project.name}.png`, fullPage: true });
  await page.getByRole("button", { name: "Linux", exact: true }).click();
  await expect(page.getByRole("combobox", { name: "Linux filesystem" })).toBeVisible();
  await expect(page.locator(".repo-group")).toHaveCount(6);
});
test("copies the real prompt even when the async Clipboard API is denied", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read"]);
  await page.addInitScript(() => {
    Object.defineProperty(navigator.clipboard, "writeText", {
      value: async () => { throw new Error("denied"); },
    });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Onboard your agent to Twig" }).click();
  await expect(page.getByRole("status")).toHaveText("Setup prompt copied");
  expect(await page.evaluate(async (prompt) =>
    await navigator.clipboard.readText() === prompt, setupPrompt)).toBe(true);
  await expect(page.getByText(setupPrompt, { exact: true })).toHaveCount(0);
});

test("does not dump the prompt or claim success when both copy methods fail", async ({ page }) => {
  await page.addInitScript(() => {
    document.execCommand = () => false;
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: async () => { throw new Error("denied"); } },
    });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Onboard your agent to Twig" }).click();
  await expect(page.getByRole("status")).toHaveText("Couldn’t copy. Please try again.");
  await expect(page.getByText(setupPrompt, { exact: true })).toHaveCount(0);
});

const visitors = [
  { os: "Windows", saving: 95, agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0 Safari/537.36" },
  { os: "Linux", saving: 98, agent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0 Safari/537.36" },
];
for (const visitor of visitors) {
  test.describe(`a ${visitor.os} visitor`, () => {
    test.use({ userAgent: visitor.agent });
    test("sees their platform first, with its largest saving in the headline", async ({ page }) => {
      await page.goto("/");
      await expect(page.getByRole("button", { name: visitor.os, exact: true })).toHaveAttribute("aria-pressed", "true");
      await expect(page.locator(".description")).toContainText(`up to ${visitor.saving}% less space on disk`);
    });
  });
}
test("the headline follows the platform and filesystem shown", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Linux", exact: true }).click();
  await page.getByRole("combobox", { name: "Linux filesystem" }).selectOption("xfs");
  await expect(page.locator(".description")).toContainText("up to 99% less space on disk");
  await page.getByRole("button", { name: "Windows", exact: true }).click();
  await expect(page.locator(".description")).toContainText("up to 95% less space on disk");
});
