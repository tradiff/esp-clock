const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

function preview() {
  const document = { getElementById: () => null, querySelector: () => null, querySelectorAll: () => [], addEventListener() {}, hidden: false };
  const context = vm.createContext({
    document, setInterval() {}, setTimeout() {}, clearTimeout() {},
    requestAnimationFrame: () => 1, cancelAnimationFrame() {},
    fetch: async () => { throw Error("offline"); }
  });
  for (const file of ["pixels.js", "app.js"]) {
    vm.runInContext(fs.readFileSync(path.join(__dirname, "../assets", file), "utf8"), context);
  }
  return context;
}

test("Orbit preview rotates the gradient in either direction and wraps", () => {
  const context = preview();
  assert.deepEqual(Array.from(vm.runInContext(`(() => {
    const animation = {params:{direction:0,gradient:{stops:[
      {position:0,color:"#FF0000"},{position:25,color:"#00FF00"},
      {position:50,color:"#0000FF"},{position:75,color:"#FFFFFF"}]}}};
    const points = [{x:65535,y:32768},{x:32767,y:65535},{x:0,y:32768},{x:32768,y:0}];
    const frames = [0, 384 * 592, 1536 * 592].map(phase =>
      points.map(point => PREVIEW_RENDERERS.orbit(animation, phase)(point)));
    animation.params.direction = 1;
    frames.push(points.map(point => PREVIEW_RENDERERS.orbit(animation, 384 * 592)(point)));
    return frames;
  })()`, context), row => Array.from(row)), [
    ["#ff0000", "#00ff00", "#0001ff", "#ffffff"],
    ["#00ff00", "#0000ff", "#fefeff", "#ff0000"],
    ["#ff0000", "#00ff00", "#0001ff", "#ffffff"],
    ["#ffffff", "#ff0000", "#01ff00", "#0000ff"]
  ]);
});

test("Signal Bloom preview cycles through pulse colors", () => {
  const { context, svg } = clock();
  vm.runInContext(`
    animationCatalog.push({id:"signal_bloom",params:[
      {key:"base_color",type:"color"},{key:"pulse_colors",type:"color_list",min:1,max:7}
    ]});
    lastStatus.animation = {id:"signal_bloom",params:{
      base_color:"#8000FF",pulse_colors:["#FF0000","#00FF00"]
    }};
  `, context);
  const pixel = svg.children.find(p => p.attrs["data-colon"] === "0");
  const colors = [36364, 396364, 756364].map(phase => {
    context.paintClockPreview(phase);
    assert.equal(pixel.attrs.class, "seg seg-on");
    return pixel.style.fill;
  });
  assert.deepEqual(colors, ["#ff0000", "#00ff00", "#ff0000"]);
});

test("Ripple preview changes colors across the display and over time", () => {
  const { context, svg } = clock();
  vm.runInContext(`
    config.strip.color_gamma_tenths = 10;
    animationCatalog.push({id:"ripple",params:[{key:"gradient",type:"gradient"}]});
    lastStatus.animation = {id:"ripple",params:{gradient:{stops:[
      {position:0,color:"#FF0000"},{position:50,color:"#0000FF"}
    ]}}};
  `, context);
  const colors = phase => {
    context.paintClockPreview(phase);
    return svg.children.filter(p => p.attrs.class === "seg seg-on").map(p => p.style.fill);
  };
  const first = colors(0);
  const later = colors(50000);
  assert.ok(new Set(first).size > 1);
  assert.notDeepEqual(first, later);
});

function strip() {
  let index = 0;
  return {
    pixel_count: 128, color_gamma_tenths: 28,
    digits: Array.from({ length: 4 }, () => Object.fromEntries(
      ["a", "b", "c", "d", "e", "f", "g"].map(s => {
        const range = { start: index, end: index + 3 };
        index += 4;
        return [s, [range]];
      })
    )),
    colon: [[{ start: 112, end: 117 }], [{ start: 118, end: 123 }]]
  };
}

class Element {
  constructor() {
    this.attrs = {};
    this.children = [];
    this.style = { setProperty() {} };
  }
  setAttribute(key, value) { this.attrs[key] = value; }
  getAttribute(key) { return this.attrs[key] ?? null; }
  replaceChildren() { this.children = []; }
  appendChild(child) { this.children.push(child); }
  querySelectorAll(selector) {
    if (selector === "[data-digit], [data-colon]") return this.children;
    return this.children.filter(child => selector === "[data-digit]"
      ? child.attrs["data-digit"] !== undefined : child.attrs["data-colon"] !== undefined);
  }
}

test("startup preview stays unavailable until animation defaults are loaded", () => {
  const { context, svg } = clock();
  let scheduled = 0, cancelled = 0;
  context.requestAnimationFrame = () => ++scheduled;
  context.cancelAnimationFrame = () => { cancelled++; };
  context.renderClockPreview();
  assert.ok(svg.children.some(pixel => pixel.attrs.class === "seg seg-on"));
  vm.runInContext('lastStatus.local_time = null; animationCatalog = []', context);
  context.renderClockPreview();
  assert.ok(svg.children.every(pixel => pixel.attrs.class === "seg"));
  assert.equal(svg.attrs["aria-label"], "Animation preview unavailable");
  assert.equal(cancelled, 1);
  assert.doesNotThrow(() => context.stepPreview(100));
  assert.equal(scheduled, 1);
  vm.runInContext(`animationCatalog = [{id:"wipe",params:[
    {key:"direction",default:0},{key:"spread",default:0},
    {key:"gradient",type:"gradient",default:{stops:[{position:0,color:"#FF0000"},{position:50,color:"#0000FF"}]}}
  ]}]`, context);
  context.renderClockPreview();
  assert.ok(svg.children.some(pixel => pixel.attrs.class === "seg seg-on"));
  assert.equal(scheduled, 2);
});

function clock() {
  const context = preview();
  const svg = new Element();
  context.document.getElementById = id => id === "clockSvg" ? svg : null;
  context.document.createElementNS = () => new Element();
  context.fixture = strip();
  vm.runInContext(`
    config = {strip:fixture,startup_brightness:2};
    animationCatalog = [
      {id:"solid",params:[{key:"color",type:"color"}]},
      {id:"wipe",params:[{key:"gradient",type:"gradient"}]},
      {id:"color_loop",params:[{key:"gradient",type:"gradient"}]},
      {id:"digit_chase",params:[]}
    ];
    lastStatus = {
      display:{configured:true}, faults:{}, local_time:"01:11", brightness:100,
      animation:{id:"solid",speed:50,params:{color:"#FF0000"}}
    };
  `, context);
  context.buildClockSvg();
  return { context, svg };
}

test("preview requires catalog metadata and valid gradient parameters", () => {
  const { context, svg } = clock();
  vm.runInContext(`lastStatus.animation = {id:"color_loop",params:{gradient:null}}`, context);
  context.paintClockPreview(0);
  assert.equal(svg.attrs["aria-label"], "Animation preview unavailable");
  vm.runInContext(`lastStatus.animation.params.gradient = {stops:[
    {position:0,color:"#FF0000"},{position:50,color:"#0000FF"}]}`, context);
  context.paintClockPreview(0);
  assert.ok(svg.children.some(pixel => pixel.attrs.class === "seg seg-on"));
  vm.runInContext("animationCatalog = []", context);
  context.paintClockPreview(0);
  assert.equal(svg.attrs["aria-label"], "Animation preview unavailable");
});

test("shared geometry preserves Pixel count, range direction, lanes and colon grouping", () => {
  const { displayPixels } = preview();
  const layout = strip();
  layout.digits[0].a.push({ start: 127, end: 124 });
  const pixels = displayPixels(layout);
  assert.equal(pixels.length, 128);
  assert.equal(new Set(pixels.map(p => p.index)).size, 128);
  const a = pixels.filter(p => p.group === 0);
  assert.deepEqual(Array.from(a, p => p.index), [0, 1, 2, 3, 127, 126, 125, 124]);
  assert.equal(a[0].x, a[4].x);
  assert.notEqual(a[0].cy, a[4].cy);
  assert.ok(a[0].position < a[3].position);
  assert.equal(pixels.find(p => p.index === 112).dot, 0);
  assert.equal(pixels.find(p => p.index === 118).dot, 1);
  layout.digits[0].a = [];
  const empty = displayPixels(layout).filter(p => p.group === 0);
  assert.ok(empty.length && empty.every(p => p.index === null));
});

test("top preview draws mapped Pixels and preserves clock masks, colors and faults", () => {
  const { context, svg } = clock();
  assert.equal(svg.children.length, 124);
  assert.ok(svg.children.every(p => Number(p.attrs.width) > 2.4 && Number(p.attrs.height) > 2.4));
  context.paintClockPreview(0);
  assert.equal(svg.children.filter(p => p.attrs.class.includes("seg-on")).length, 36);
  assert.ok(svg.children.filter(p => p.attrs["data-digit"] === "0").every(p => p.attrs.class === "seg"));
  assert.ok(svg.children.filter(p => p.attrs.class.includes("seg-on")).every(p => p.style.fill.toUpperCase() === "#FF0000"));
  vm.runInContext("lastStatus.faults.wifi_disconnected = true", context);
  context.paintClockPreview(0);
  assert.ok(svg.querySelectorAll("[data-colon]").every(p => p.attrs.class.includes("seg-fault")));
  vm.runInContext("lastStatus.display.configured = false", context);
  context.paintClockPreview(0);
  assert.ok(svg.children.every(p => p.attrs.class === "seg"));
});

test("normal preview omits an unmapped colon dot and preserves chase step positions", () => {
  const { context, svg } = clock();
  vm.runInContext("config.strip.colon[0] = []", context);
  context.buildClockSvg();
  assert.equal(svg.children.filter(p => p.attrs["data-colon"] === "0").length, 0);
  assert.equal(svg.children.filter(p => p.attrs["data-colon"] === "1").length, 6);
  assert.equal(vm.runInContext("previewColonSteps", context), 2);
  vm.runInContext("config.strip.colon = [config.strip.colon[1], []]", context);
  context.buildClockSvg();
  assert.equal(vm.runInContext("previewColonSteps", context), 1);
});

test("colon ranges form vertical strips with directional indexes and separate lanes", () => {
  const { displayPixels } = preview();
  const layout = strip();
  layout.colon = [
    [{start:112,end:114}, {start:117,end:115}],
    [{start:118,end:120}, {start:123,end:121}]
  ];
  const colon = displayPixels(layout).filter(p => p.group >= 28);
  for (let lane = 0; lane < 4; lane++) {
    const range = layout.colon[Math.floor(lane / 2)][lane % 2];
    const pixels = colon.filter(p => p.group === 28 + Math.floor(lane / 2) && p.range === lane % 2);
    assert.equal(new Set(pixels.map(p => p.cx)).size, 1);
    assert.ok(pixels.every((p, i) => i === 0 || p.cy > pixels[i - 1].cy));
    assert.equal(pixels[0].dot, lane < 2 ? 0 : 1);
    assert.deepEqual(Array.from(pixels, p => p.index), lane % 2
      ? [range.start, range.start - 1, range.end]
      : [range.start, range.start + 1, range.end]);
  }
  assert.notEqual(colon[0].cx, colon[3].cx);
  const single = displayPixels(strip()).filter(p => p.group === 28 && p.dot === 0);
  assert.equal(new Set(single.map(p => p.cx)).size, 1);
  assert.equal(new Set(single.map(p => p.cy)).size, 6);
});

test("Pixel cells nearly fill each range and lane without changing animation geometry", () => {
  const { displayPixels } = preview();
  const layout = strip();
  layout.digits[0].a.push({ start: 127, end: 124 });
  const pixels = displayPixels(layout);
  const a = pixels.filter(p => p.group === 0);
  assert.ok(Math.abs(a[1].cx - a[0].cx - a[0].width - 0.3) < 1e-10);
  assert.ok(Math.abs(a[4].cy - a[0].cy - a[0].height - 0.3) < 1e-10);
  assert.equal(a[0].x, Math.round((5 + 26 / 8) / 222 * 65535));
  const vertical = pixels.find(p => p.group === 1);
  assert.ok(vertical.width > a[0].height);
  assert.equal(vertical.height, a[0].width);
  const colon = pixels.filter(p => p.group >= 28);
  assert.equal(new Set(colon.map(p => `${p.cx},${p.cy}`)).size, 12);
  assert.ok(colon.every(p => p.width > 2.4 && p.height > 2.4));
  for (const left of colon) for (const right of colon) {
    if (left === right || left.dot !== right.dot) continue;
    assert.ok(Math.abs(left.cx - right.cx) >= (left.width + right.width) / 2 ||
      Math.abs(left.cy - right.cy) >= (left.height + right.height) / 2);
  }
});

test("Pixels tile the full horizontal or vertical segment for any range length", () => {
  const { displayPixels } = preview();
  for (const count of [1, 2, 3, 4, 32, 512]) {
    const layout = strip();
    layout.pixel_count = 512;
    layout.digits[0].a = [{start:0,end:count-1}];
    layout.digits[0].b = [{start:0,end:count-1}];
    const pixels = displayPixels(layout);
    const gap = Math.min(0.3, 26 / count * 0.1);
    for (const group of [0, 1]) {
      const segment = pixels.filter(p => p.group === group);
      const horizontal = group === 0;
      assert.equal(segment.length, count);
      const first = segment[0], last = segment.at(-1);
      const extent = horizontal ? last.cx - first.cx + first.width : last.cy - first.cy + first.height;
      assert.ok(Math.abs(extent - (26 - gap)) < 1e-9);
      assert.ok(Math.abs((horizontal ? first.height : first.width) - 8.7) < 1e-9);
    }
  }
  const layout = strip();
  layout.digits[0].a = [{start:0,end:0},{start:1,end:2}];
  const a = displayPixels(layout).filter(p => p.group === 0);
  assert.ok(Math.abs(a[0].width - 25.7) < 1e-9);
  assert.ok(Math.abs(a[1].width - 12.7) < 1e-9);
  assert.ok(Math.abs(a[0].height - 4.2) < 1e-9);
  assert.ok(Math.abs(a[1].height - 4.2) < 1e-9);
});

test("top preview refreshes changed layouts and renders gradients and chase within segments", () => {
  const { context, svg } = clock();
  const first = svg.children[0];
  context.buildClockSvg();
  assert.equal(svg.children[0], first);
  vm.runInContext("config.strip.digits[0].a.push({start:127,end:124})", context);
  context.buildClockSvg();
  assert.equal(svg.children.length, 128);
  assert.notEqual(svg.children[0], first);
  vm.runInContext(`lastStatus.animation = {id:"wipe",params:{spread:100,direction:0,
    gradient:{stops:[{position:0,color:"#FF0000"},{position:50,color:"#0000FF"}]}}}`, context);
  context.paintClockPreview(0);
  const segment = () => svg.children.filter(p => p.attrs["data-digit"] === "1" && p.attrs["data-seg"] === "1");
  const horizontal = () => svg.children.filter(p => p.attrs["data-digit"] === "1" && p.attrs["data-seg"] === "0");
  vm.runInContext('lastStatus.local_time = "08:11"', context);
  context.paintClockPreview(0);
  assert.ok(new Set(horizontal().map(p => p.style.fill)).size > 1);
  vm.runInContext(`
    lastStatus.local_time = "01:11";
    lastStatus.animation = {id:"digit_chase",params:{tail:10,base_color:"#0000FF",chase_color:"#FF0000"}};
  `, context);
  context.paintClockPreview(9000);
  assert.ok(new Set(segment().map(p => p.style.fill)).size > 1);
});
