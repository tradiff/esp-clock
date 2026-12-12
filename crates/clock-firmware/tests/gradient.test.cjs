const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

function element() {
  return {
    children: [], parentNode: null, style: { setProperty(key, value) { this[key] = value; } }, dataset: {},
    append(...nodes) {
      for (const node of nodes) {
        if (typeof node !== "object" || node === null) continue;
        if (node.parentNode) node.parentNode.children.splice(node.parentNode.children.indexOf(node), 1);
        node.parentNode = this;
        this.children.push(node);
      }
    },
    replaceChildren() { for (const child of this.children) child.parentNode = null; this.children = []; },
    setAttribute(key, value) { this[key] = value; },
    getAttribute(key) { return this[key]; },
    showModal() { this.open = true; },
    close() { this.open = false; },
    showPopover() {
      this.onbeforetoggle?.({ newState: "open" });
      this.popoverOpen = true;
      this.ontoggle?.({ newState: "open" });
    },
    hidePopover() {
      this.popoverOpen = false;
      this.ontoggle?.({ newState: "closed" });
    },
    focus() { this.focusCount = (this.focusCount || 0) + 1; },
    scrollIntoView() {}, setCustomValidity() {}, reportValidity() {},
    get lastElementChild() { return this.children.at(-1); }
  };
}

test("gradient dialog edits a draft, cancels, applies, and redistributes", () => {
  const elements = new Map();
  const document = {
    getElementById(id) {
      if (id === "clockSvg") return null;
      if (!elements.has(id)) elements.set(id, element());
      return elements.get(id);
    },
    createElement: element,
    querySelector: () => null,
    querySelectorAll: () => [],
    addEventListener() {}
  };
  const context = vm.createContext({
    document, setTimeout() {}, clearTimeout() {}, setInterval() {},
    addEventListener() {},
    fetch: async () => { throw Error("offline"); }
  });
  const source = fs.readFileSync(path.join(__dirname, "../assets/app.js"), "utf8");
  vm.runInContext(source, context);
  vm.runInContext(`
    sendLiveNow = () => {};
    config = {};
    animationCatalog = [{id:"wipe", params:[{key:"gradient",label:"Gradient",type:"gradient",
      default:{stops:[{position:25,color:"#FF0000"},{position:75,color:"#0000FF"}]}}]}];
    document.getElementById("brightness").value = "20";
    document.getElementById("animationSpeed").value = "50";
    document.getElementById("animationId").value = "wipe";
    renderParamFields(animationCatalog[0], {});
  `, context);
  const button = elements.get("animationParams").children[0].children[1];
  const payload = () => vm.runInContext("currentLivePayload({strict:true}).animation.params.gradient.stops", context);
  button.onclick();
  assert.equal(elements.get("gradientDialog").open, true);
  assert.equal(elements.get("gradientPickerHome").children[0], elements.get("colorPicker"));
  assert.equal(elements.get("colorPicker").parentNode, elements.get("gradientPickerHome"));
  elements.get("colorHex").value = "#00FF00";
  elements.get("colorHex").onchange();
  elements.get("gradientCancel").onclick();
  assert.equal(payload()[0].color, "#FF0000");
  button.onclick();
  elements.get("colorHex").value = "#00FF00";
  elements.get("colorHex").onchange();
  elements.get("gradientAdd").onclick();
  elements.get("gradientRedistribute").onclick();
  assert.deepEqual(Array.from(vm.runInContext("gradientDraft.stops.map(s => s.position).sort((a,b)=>a-b)", context)), [0, 33, 67]);
  elements.get("gradientApply").onclick();
  assert.equal(payload().length, 3);
  assert.equal(payload()[0].color, "#00FF00");
  vm.runInContext(`openColorDialog(
    {value:"#FF0000"}, {style:{setProperty(){}}}, {textContent:""}, "Color")`, context);
  assert.equal(elements.get("colorPickerHome").children[0], elements.get("colorPicker"));
  assert.equal(elements.get("colorPicker").parentNode, elements.get("colorPickerHome"));
  assert.equal(elements.get("gradientPickerHome").children.length, 0);
  assert.equal(vm.runInContext(`rgbToHex(...gradientRgb({stops:[
    {position:25,color:"#FF0000"},{position:75,color:"#0000FF"}
  ]}, 0))`, context), "#fd00ff");
  assert.equal(vm.runInContext(`PREVIEW_RENDERERS.wipe(
    {params:{spread:0,direction:0,gradient:animationCatalog[0].params[0].default}},
    384 * 250)({x:0,y:0})`, context), "#ff0000");
  assert.equal(vm.runInContext(`PREVIEW_RENDERERS.color_loop(
    {params:{gradient:animationCatalog[0].params[0].default}},
    384 * 250)({x:65535,y:65535})`, context), "#ff0000");
  assert.equal(vm.runInContext(`rgbToHex(...gradientRgb({stops:[
    {position:0,color:"#FF0000"},{position:17,color:"#FFFF00"},
    {position:33,color:"#00FF00"},{position:50,color:"#00FFFF"},
    {position:67,color:"#0000FF"},{position:83,color:"#FF00FF"}
  ]}, 128))`, context), "#ff7d00");
  const swatches = vm.runInContext(`[
    makeSwatchChip({id:"wipe",params:{gradient:{stops:[
      {position:0,color:"#FF0000"},{position:50,color:"#0000FF"}]}}}),
    makeSwatchChip({id:"wipe",params:{gradient:{stops:[
      {position:0,color:"#00FF00"},{position:50,color:"#FFFFFF"}]}}})
  ]`, context);
  assert.notEqual(swatches[0].style["--swatch"], swatches[1].style["--swatch"]);
  assert.match(swatches[0].style["--swatch"], /^linear-gradient/);
  assert.equal(vm.runInContext(`validGradient({stops:[null,{position:50,color:"#FFFFFF"}]})`, context), false);
});

test("color list edits and orders pulse colors", () => {
  const elements = new Map();
  const document = {
    getElementById(id) {
      if (id === "clockSvg") return null;
      if (!elements.has(id)) elements.set(id, element());
      return elements.get(id);
    },
    createElement: element,
    querySelector: () => null,
    querySelectorAll: () => [],
    addEventListener() {}
  };
  const context = vm.createContext({
    document, setTimeout() {}, clearTimeout() {}, setInterval() {},
    addEventListener() {},
    fetch: async () => { throw Error("offline"); }
  });
  vm.runInContext(fs.readFileSync(path.join(__dirname, "../assets/app.js"), "utf8"), context);
  vm.runInContext(`
    sendLiveNow = () => {};
    config = {};
    animationCatalog = [{id:"signal_bloom",params:[
      {key:"pulse_colors",label:"Pulse colors",type:"color_list",min:1,max:7,default:["#FF0000"]}
    ]}];
    document.getElementById("brightness").value = "20";
    document.getElementById("animationSpeed").value = "50";
    document.getElementById("animationId").value = "signal_bloom";
    renderParamFields(animationCatalog[0], {});
  `, context);
  const field = elements.get("animationParams").children[0];
  const rows = field.children[1], add = field.children[2];
  const payload = () => Array.from(vm.runInContext("currentLivePayload({strict:true}).animation.params.pulse_colors", context));
  assert.equal(rows.children[0].children[3].disabled, true);
  add.onclick();
  rows.children[1].children[0].onclick();
  elements.get("colorHex").value = "#00FF00";
  elements.get("colorForm").onsubmit({preventDefault() {}});
  assert.deepEqual(payload(), ["#FF0000", "#00FF00"]);
  rows.children[1].children[1].onclick();
  assert.deepEqual(payload(), ["#00FF00", "#FF0000"]);
  rows.children[0].children[3].onclick();
  assert.deepEqual(payload(), ["#FF0000"]);
  for (let i = 1; i < 7; i++) add.onclick();
  assert.equal(add.disabled, true);
});

test("palette dropdown edits drafts, supports keyboard selection, and survives Preset serialization", () => {
  const elements = new Map();
  const context = vm.createContext({
    document: {
      documentElement: { clientWidth: 1280, clientHeight: 900 },
      getElementById(id) {
        if (id === "clockSvg") return null;
        if (!elements.has(id)) elements.set(id, element());
        return elements.get(id);
      },
      createElement: element,
      querySelector: () => null,
      querySelectorAll: () => [],
      addEventListener() {}
    },
    setTimeout() {}, clearTimeout() {}, setInterval() {},
    addEventListener() {},
    fetch: async () => { throw Error("offline"); }
  });
  vm.runInContext(fs.readFileSync(path.join(__dirname, "../assets/app.js"), "utf8"), context);
  vm.runInContext(`
    sendLiveNow = () => {};
    config = {};
    gradientPalettes = [{ id: "sunset", name: "Sunset", gradient: { stops: [
      { position: 0, color: "#8000FF" }, { position: 20, color: "#FF0088" },
      { position: 40, color: "#FF4400" }, { position: 60, color: "#FFBB00" },
      { position: 80, color: "#FF1E44" }
    ] } }, { id: "ocean", name: "Ocean", gradient: { stops: [
      { position: 0, color: "#0044FF" }, { position: 50, color: "#00FFFF" }
    ] } }];
    animationCatalog = [{ id: "wipe", params: [
      { key: "gradient", label: "Gradient", type: "gradient", default: { palette: "sunset" } }
    ] }];
    document.getElementById("brightness").value = "20";
    document.getElementById("animationSpeed").value = "50";
    document.getElementById("animationId").value = "wipe";
    renderParamFields(animationCatalog[0], {});
  `, context);
  const run = source => vm.runInContext(source, context);
  const payload = () => JSON.parse(run("JSON.stringify(currentLivePayload({strict:true}))"));
  const open = () => elements.get("animationParams").children[0].children[1].onclick();
  const palette = () => elements.get("gradientPalettes").children[0];
  const summaryName = () => run("gradientControls.get('gradient').paletteName");
  assert.equal(summaryName().textContent, "Sunset");
  assert.equal(summaryName().hidden, false);
  assert.equal(elements.get("animationParams").children[0].children[1]["aria-describedby"], summaryName().id);
  open();
  assert.equal(elements.get("gradientPalettes").children.length, 2);
  assert.equal(palette()["aria-selected"], "true");
  assert.equal(elements.get("gradientPaletteName").textContent, "Sunset");
  assert.equal(elements.get("gradientPalette")["aria-label"], "Palette: Sunset");
  assert.equal(elements.get("gradientPaletteSwatch").style.background, elements.get("gradientTrack").style.background);
  assert.deepEqual(payload().animation.params.gradient, { palette: "sunset" });
  elements.get("colorHex").value = "#00FF00";
  elements.get("colorHex").onchange();
  assert.equal(palette()["aria-selected"], "false");
  assert.equal(elements.get("gradientPaletteName").textContent, "Custom");
  assert.equal(summaryName().textContent, "Sunset", "draft changes leave the Parameters summary unchanged");
  assert.deepEqual(payload().animation.params.gradient, { palette: "sunset" }, "draft does not change live controls");
  elements.get("gradientApply").onclick();
  assert.equal(payload().animation.params.gradient.stops[0].color, "#00FF00");
  assert.equal(summaryName().textContent, "");
  assert.equal(summaryName().hidden, true, "custom gradients have no palette name");
  open();
  assert.equal(palette()["aria-selected"], "false");
  palette().onclick();
  assert.equal(palette()["aria-selected"], "true");
  elements.get("gradientApply").onclick();
  assert.equal(summaryName().textContent, "Sunset");
  assert.equal(summaryName().hidden, false);
  open();
  elements.get("gradientPalettes").children[1].onclick();
  elements.get("gradientApply").onclick();
  const saved = JSON.parse(JSON.stringify({ name: "Evening", ...payload() }));
  run(`renderParamFields(animationCatalog[0], ${JSON.stringify(saved.animation.params)})`);
  open();
  assert.equal(elements.get("gradientPalettes").children[1]["aria-selected"], "true");
  assert.equal(elements.get("gradientPaletteName").textContent, "Ocean");
  assert.equal(summaryName().textContent, "Ocean");
  assert.deepEqual(payload().animation.params.gradient, { palette: "ocean" });
  assert.equal(elements.get("gradientTrack").children.length, 2);
  elements.get("gradientCancel").onclick();
  run(`renderParamFields(animationCatalog[0], {})`);
  open();
  assert.equal(palette()["aria-selected"], "true");
  assert.equal(elements.get("gradientTrack").children.length, 5);
  assert.equal(run("animationText(currentLivePayload().animation).includes('Sunset')"), true);
  assert.equal(run("validGradient({palette:'missing'})"), false);
  assert.equal(run("validGradient({palette:'sunset',stops:[]})"), false);
  assert.equal(run(`gradientPalettes[0].gradient.stops[0].color`), "#8000FF");
  assert.equal(run("rgbToHex(...gradientRgb({palette:'sunset'}, 0))"), "#8000ff");
  assert.match(run("animationSwatch(currentLivePayload().animation)"), /^linear-gradient/);
  elements.get("gradientPosition").value = "1";
  elements.get("gradientPosition").onchange();
  assert.equal(palette()["aria-selected"], "false");
  elements.get("gradientCancel").onclick();
  open();
  assert.equal(palette()["aria-selected"], "true");
  run(`renderParamFields(animationCatalog[0], {gradient: gradientPalettes[0].gradient})`);
  assert.equal(summaryName().textContent, "Sunset", "matching saved stops also show the palette name");
  open();
  assert.equal(palette()["aria-selected"], "true", "matching saved stops also select the palette");

  const trigger = elements.get("gradientPalette"), list = elements.get("gradientPalettes");
  trigger.getBoundingClientRect = () => ({ width: 280, right: 900, bottom: 200 });
  trigger.onkeydown({ key: "ArrowDown", preventDefault() {} });
  assert.equal(list.popoverOpen, true);
  assert.equal(trigger["aria-expanded"], "true");
  assert.equal(list.style.width, "300px");
  assert.equal(palette().focusCount, 1);
  const ocean = list.children[1];
  for (const key of ["ArrowDown", "End", "ArrowUp", "Home"]) {
    const next = ["ArrowDown", "End"].includes(key) ? ocean : palette();
    const before = next.focusCount || 0;
    list.onkeydown({ key, target: key === "ArrowUp" ? ocean : palette(), preventDefault() {} });
    assert.equal(next.focusCount, before + 1, key);
  }
  ocean.onclick();
  assert.equal(list.popoverOpen, false);
  assert.equal(trigger["aria-expanded"], "false");
  assert.equal(elements.get("gradientPaletteName").textContent, "Ocean");
  assert.equal(ocean["aria-selected"], "true");
  assert.deepEqual(payload().animation.params.gradient, { palette: "sunset" }, "selection remains a draft");
  trigger.onkeydown({ key: "ArrowUp", preventDefault() {} });
  assert.equal(ocean.focusCount, 3, "reopening focuses the selected palette");
  const beforeTab = trigger.focusCount;
  list.onkeydown({ key: "Tab" });
  assert.equal(list.popoverOpen, false);
  assert.equal(trigger.focusCount, beforeTab + 1, "Tab leaves focus outside the hidden popup");
  elements.get("gradientCancel").onclick();
  open();
  assert.equal(elements.get("gradientPaletteName").textContent, "Sunset");
  elements.get("gradientCancel").onclick();
});
