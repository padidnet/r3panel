(function() {
  "use strict";
  const IS_DEV = false;
  const equalFn = (a, b) => a === b;
  const $PROXY = /* @__PURE__ */ Symbol("solid-proxy");
  const SUPPORTS_PROXY = typeof Proxy === "function";
  const $TRACK = /* @__PURE__ */ Symbol("solid-track");
  const signalOptions = {
    equals: equalFn
  };
  let runEffects = runQueue;
  const STALE = 1;
  const PENDING = 2;
  const UNOWNED = {
    owned: null,
    cleanups: null,
    context: null,
    owner: null
  };
  var Owner = null;
  let Transition = null;
  let ExternalSourceConfig = null;
  let Listener = null;
  let Updates = null;
  let Effects = null;
  let ExecCount = 0;
  function createRoot(fn, detachedOwner) {
    const listener = Listener, owner = Owner, unowned = fn.length === 0, current = detachedOwner === void 0 ? owner : detachedOwner, root = unowned ? UNOWNED : {
      owned: null,
      cleanups: null,
      context: current ? current.context : null,
      owner: current
    }, updateFn = unowned ? fn : () => fn(createDisposer(root));
    Owner = root;
    Listener = null;
    try {
      return runUpdates(updateFn, true);
    } finally {
      Listener = listener;
      Owner = owner;
    }
  }
  function createDisposer(root) {
    return () => untrack(() => cleanNode(root));
  }
  function createSignal(value, options) {
    options = options ? Object.assign({}, signalOptions, options) : signalOptions;
    const s = {
      value,
      observers: null,
      observerSlots: null,
      comparator: options.equals || void 0
    };
    const setter = (value2) => {
      if (typeof value2 === "function") {
        value2 = value2(s.value);
      }
      return writeSignal(s, value2);
    };
    return [readSignal.bind(s), setter];
  }
  function createRenderEffect(fn, value, options) {
    const c = createComputation(fn, value, false, STALE);
    updateComputation(c);
  }
  function createEffect(fn, value, options) {
    runEffects = runUserEffects;
    const c = createComputation(fn, value, false, STALE);
    if (!options || !options.render) c.user = true;
    Effects ? Effects.push(c) : updateComputation(c);
  }
  function createMemo(fn, value, options) {
    options = options ? Object.assign({}, signalOptions, options) : signalOptions;
    const c = createComputation(fn, value, true, 0);
    c.observers = null;
    c.observerSlots = null;
    c.comparator = options.equals || void 0;
    updateComputation(c);
    return readSignal.bind(c);
  }
  function untrack(fn) {
    if (Listener === null) return fn();
    const listener = Listener;
    Listener = null;
    try {
      if (ExternalSourceConfig) ;
      return fn();
    } finally {
      Listener = listener;
    }
  }
  function on(deps, fn, options) {
    const isArray = Array.isArray(deps);
    let prevInput;
    return (prevValue) => {
      let input;
      if (isArray) {
        input = Array(deps.length);
        for (let i = 0; i < deps.length; i++) input[i] = deps[i]();
      } else input = deps();
      const result = untrack(() => fn(input, prevInput, prevValue));
      prevInput = input;
      return result;
    };
  }
  function onMount(fn) {
    createEffect(() => untrack(fn));
  }
  function onCleanup(fn) {
    if (Owner === null) ;
    else if (Owner.cleanups === null) Owner.cleanups = [fn];
    else Owner.cleanups.push(fn);
    return fn;
  }
  function getOwner() {
    return Owner;
  }
  function runWithOwner(o, fn) {
    const prev = Owner;
    const prevListener = Listener;
    Owner = o;
    Listener = null;
    try {
      return runUpdates(fn, true);
    } catch (err) {
      handleError(err);
    } finally {
      Owner = prev;
      Listener = prevListener;
    }
  }
  function repairObserverSlots(source) {
    source.observerSlots = source.observers.map((observer, slot) => {
      const sources = observer.sources;
      if (!sources) return -1;
      for (let i = sources.length - 1; i >= 0; i--) {
        if (sources[i] === source && observer.sourceSlots && observer.sourceSlots[i] === slot) return i;
      }
      return sources.lastIndexOf(source);
    });
  }
  function readSignal() {
    if (this.sources && this.state) {
      if (this.state === STALE) updateComputation(this);
      else {
        const updates = Updates;
        Updates = null;
        runUpdates(() => lookUpstream(this), false);
        Updates = updates;
      }
    }
    if (Listener) {
      const observers = this.observers;
      if (!observers || observers[observers.length - 1] !== Listener) {
        const sSlot = observers ? observers.length : 0;
        if (!Listener.sources) {
          const sources = [this];
          const sourceSlots = [sSlot];
          Listener.sources = sources;
          Listener.sourceSlots = sourceSlots;
        } else {
          Listener.sources.push(this);
          Listener.sourceSlots.push(sSlot);
        }
        if (!observers) {
          const newObservers = [Listener];
          const newObserverSlots = [Listener.sources.length - 1];
          this.observers = newObservers;
          this.observerSlots = newObserverSlots;
        } else {
          if (!this.observerSlots || this.observerSlots.length !== observers.length) repairObserverSlots(this);
          observers.push(Listener);
          this.observerSlots.push(Listener.sources.length - 1);
        }
      }
    }
    return this.value;
  }
  function writeSignal(node, value, isComp) {
    let current = node.value;
    if (!node.comparator || !node.comparator(current, value)) {
      node.value = value;
      if (node.observers && node.observers.length) {
        runUpdates(() => {
          for (let i = 0; i < node.observers.length; i += 1) {
            const o = node.observers[i];
            const TransitionRunning = Transition && Transition.running;
            if (TransitionRunning && Transition.disposed.has(o)) ;
            if (TransitionRunning ? !o.tState : !o.state) {
              if (o.pure) Updates.push(o);
              else Effects.push(o);
              if (o.observers) markDownstream(o);
            }
            if (!TransitionRunning) o.state = STALE;
          }
          if (Updates.length > 1e6) {
            Updates = [];
            if (IS_DEV) ;
            throw new Error();
          }
        }, false);
      }
    }
    return value;
  }
  function updateComputation(node) {
    if (!node.fn) return;
    cleanNode(node, true);
    const time = ExecCount;
    runComputation(node, node.value, time);
  }
  function runComputation(node, value, time) {
    let nextValue;
    const owner = Owner, listener = Listener;
    Listener = Owner = node;
    try {
      nextValue = node.fn(value);
    } catch (err) {
      if (node.pure) {
        {
          node.state = STALE;
          node.owned && node.owned.forEach((n) => cleanNode(n));
          node.owned = null;
        }
      }
      node.updatedAt = time + 1;
      return handleError(err);
    } finally {
      Listener = listener;
      Owner = owner;
    }
    if (!node.updatedAt || node.updatedAt <= time) {
      if (node.updatedAt != null && "observers" in node) {
        writeSignal(node, nextValue);
      } else node.value = nextValue;
      node.updatedAt = time;
    }
  }
  function createComputation(fn, init, pure, state = STALE, options) {
    const c = {
      fn,
      state,
      updatedAt: null,
      owned: null,
      sources: null,
      sourceSlots: null,
      cleanups: null,
      value: init,
      owner: Owner,
      context: Owner ? Owner.context : null,
      pure
    };
    if (Owner === null) ;
    else if (Owner !== UNOWNED) {
      {
        if (!Owner.owned) Owner.owned = [c];
        else Owner.owned.push(c);
      }
    }
    return c;
  }
  function runTop(node) {
    if (node.state === 0) return;
    if (node.state === PENDING) return lookUpstream(node);
    if (node.suspense && untrack(node.suspense.inFallback)) return node.suspense.effects.push(node);
    const ancestors = [node];
    while ((node = node.owner) && (!node.updatedAt || node.updatedAt < ExecCount)) {
      if (node.state) ancestors.push(node);
    }
    for (let i = ancestors.length - 1; i >= 0; i--) {
      node = ancestors[i];
      if (node.state === STALE) {
        updateComputation(node);
      } else if (node.state === PENDING) {
        const updates = Updates;
        Updates = null;
        runUpdates(() => lookUpstream(node, ancestors[0]), false);
        Updates = updates;
      }
    }
  }
  function runUpdates(fn, init) {
    if (Updates) return fn();
    let wait = false;
    if (!init) Updates = [];
    if (Effects) wait = true;
    else Effects = [];
    ExecCount++;
    try {
      const res = fn();
      completeUpdates(wait);
      return res;
    } catch (err) {
      if (!wait) Effects = null;
      Updates = null;
      handleError(err);
    }
  }
  function completeUpdates(wait) {
    if (Updates) {
      runQueue(Updates);
      Updates = null;
    }
    if (wait) return;
    const e = Effects;
    Effects = null;
    if (e.length) runUpdates(() => runEffects(e), false);
  }
  function runQueue(queue) {
    for (let i = 0; i < queue.length; i++) runTop(queue[i]);
  }
  function runUserEffects(queue) {
    let i, userLength = 0;
    for (i = 0; i < queue.length; i++) {
      const e = queue[i];
      if (!e.user) runTop(e);
      else queue[userLength++] = e;
    }
    for (i = 0; i < userLength; i++) runTop(queue[i]);
  }
  function lookUpstream(node, ignore) {
    node.state = 0;
    for (let i = 0; i < node.sources.length; i += 1) {
      const source = node.sources[i];
      if (source.sources) {
        const state = source.state;
        if (state === STALE) {
          if (source !== ignore && (!source.updatedAt || source.updatedAt < ExecCount)) runTop(source);
        } else if (state === PENDING) lookUpstream(source, ignore);
      }
    }
  }
  function markDownstream(node) {
    for (let i = 0; i < node.observers.length; i += 1) {
      const o = node.observers[i];
      if (!o.state) {
        o.state = PENDING;
        if (o.pure) Updates.push(o);
        else Effects.push(o);
        o.observers && markDownstream(o);
      }
    }
  }
  function cleanNode(node, recompute) {
    let i;
    if (node.sources) {
      while (node.sources.length) {
        const source = node.sources.pop(), index = node.sourceSlots.pop(), obs = source.observers;
        if (obs && obs.length) {
          if (!source.observerSlots || source.observerSlots.length !== obs.length) repairObserverSlots(source);
          const n = obs.pop(), s = source.observerSlots.pop();
          if (index < obs.length) {
            n.sourceSlots[s] = index;
            obs[index] = n;
            source.observerSlots[index] = s;
          }
        }
        if (!recompute && (!obs || !obs.length) && Transition) ;
      }
    }
    if (node.tOwned) {
      for (i = node.tOwned.length - 1; i >= 0; i--) cleanNode(node.tOwned[i]);
      delete node.tOwned;
    }
    if (node.owned) {
      for (i = node.owned.length - 1; i >= 0; i--) cleanNode(node.owned[i]);
      node.owned = null;
    }
    if (node.cleanups) {
      for (i = node.cleanups.length - 1; i >= 0; i--) node.cleanups[i]();
      node.cleanups = null;
    }
    node.state = 0;
  }
  function castError(err) {
    if (err instanceof Error) return err;
    return new Error(typeof err === "string" ? err : "Unknown error", {
      cause: err
    });
  }
  function handleError(err, owner = Owner) {
    const error = castError(err);
    throw error;
  }
  const FALLBACK = /* @__PURE__ */ Symbol("fallback");
  function dispose(d) {
    for (let i = 0; i < d.length; i++) d[i]();
  }
  function mapArray(list, mapFn, options = {}) {
    let items = [], mapped = [], disposers = [], len = 0, indexes = mapFn.length > 1 ? [] : null;
    onCleanup(() => dispose(disposers));
    return () => {
      let newItems = list() || [], newLen = newItems.length, i, j;
      newItems[$TRACK];
      return untrack(() => {
        let newIndices, newIndicesNext, temp, tempdisposers, tempIndexes, start, end, newEnd, item;
        if (newLen === 0) {
          if (len !== 0) {
            dispose(disposers);
            disposers = [];
            items = [];
            mapped = [];
            len = 0;
            indexes && (indexes = []);
          }
          if (options.fallback) {
            items = [FALLBACK];
            mapped[0] = createRoot((disposer) => {
              disposers[0] = disposer;
              return options.fallback();
            });
            len = 1;
          }
        } else if (len === 0) {
          mapped = new Array(newLen);
          for (j = 0; j < newLen; j++) {
            items[j] = newItems[j];
            mapped[j] = createRoot(mapper);
          }
          len = newLen;
        } else {
          temp = new Array(newLen);
          tempdisposers = new Array(newLen);
          indexes && (tempIndexes = new Array(newLen));
          for (start = 0, end = Math.min(len, newLen); start < end && items[start] === newItems[start]; start++) ;
          for (end = len - 1, newEnd = newLen - 1; end >= start && newEnd >= start && items[end] === newItems[newEnd]; end--, newEnd--) {
            temp[newEnd] = mapped[end];
            tempdisposers[newEnd] = disposers[end];
            indexes && (tempIndexes[newEnd] = indexes[end]);
          }
          newIndices = /* @__PURE__ */ new Map();
          newIndicesNext = new Array(newEnd + 1);
          for (j = newEnd; j >= start; j--) {
            item = newItems[j];
            i = newIndices.get(item);
            newIndicesNext[j] = i === void 0 ? -1 : i;
            newIndices.set(item, j);
          }
          for (i = start; i <= end; i++) {
            item = items[i];
            j = newIndices.get(item);
            if (j !== void 0 && j !== -1) {
              temp[j] = mapped[i];
              tempdisposers[j] = disposers[i];
              indexes && (tempIndexes[j] = indexes[i]);
              j = newIndicesNext[j];
              newIndices.set(item, j);
            } else disposers[i]();
          }
          for (j = start; j < newLen; j++) {
            if (j in temp) {
              mapped[j] = temp[j];
              disposers[j] = tempdisposers[j];
              if (indexes) {
                indexes[j] = tempIndexes[j];
                indexes[j](j);
              }
            } else mapped[j] = createRoot(mapper);
          }
          mapped = mapped.slice(0, len = newLen);
          items = newItems.slice(0);
        }
        return mapped;
      });
      function mapper(disposer) {
        disposers[j] = disposer;
        if (indexes) {
          const [s, set] = createSignal(j);
          indexes[j] = set;
          return mapFn(newItems[j], s);
        }
        return mapFn(newItems[j]);
      }
    };
  }
  function createComponent(Comp, props) {
    return untrack(() => Comp(props || {}));
  }
  function trueFn() {
    return true;
  }
  const propTraps = {
    get(_, property, receiver) {
      if (property === $PROXY) return receiver;
      return _.get(property);
    },
    has(_, property) {
      if (property === $PROXY) return true;
      return _.has(property);
    },
    set: trueFn,
    deleteProperty: trueFn,
    getOwnPropertyDescriptor(_, property) {
      return {
        configurable: true,
        enumerable: true,
        get() {
          return _.get(property);
        },
        set: trueFn,
        deleteProperty: trueFn
      };
    },
    ownKeys(_) {
      return _.keys();
    }
  };
  function resolveSource(s) {
    return !(s = typeof s === "function" ? s() : s) ? {} : s;
  }
  function resolveSources() {
    for (let i = 0, length = this.length; i < length; ++i) {
      const v = this[i]();
      if (v !== void 0) return v;
    }
  }
  function mergeProps(...sources) {
    let proxy = false;
    for (let i = 0; i < sources.length; i++) {
      const s = sources[i];
      proxy = proxy || !!s && $PROXY in s;
      sources[i] = typeof s === "function" ? (proxy = true, createMemo(s)) : s;
    }
    if (SUPPORTS_PROXY && proxy) {
      return new Proxy({
        get(property) {
          for (let i = sources.length - 1; i >= 0; i--) {
            const v = resolveSource(sources[i])[property];
            if (v !== void 0) return v;
          }
        },
        has(property) {
          for (let i = sources.length - 1; i >= 0; i--) {
            if (property in resolveSource(sources[i])) return true;
          }
          return false;
        },
        keys() {
          const keys = [];
          for (let i = 0; i < sources.length; i++) keys.push(...Object.keys(resolveSource(sources[i])));
          return [...new Set(keys)];
        }
      }, propTraps);
    }
    const sourcesMap = {};
    const defined = /* @__PURE__ */ Object.create(null);
    for (let i = sources.length - 1; i >= 0; i--) {
      const source = sources[i];
      if (!source) continue;
      const sourceKeys = Object.getOwnPropertyNames(source);
      for (let i2 = sourceKeys.length - 1; i2 >= 0; i2--) {
        const key = sourceKeys[i2];
        if (key === "__proto__" || key === "constructor") continue;
        const desc = Object.getOwnPropertyDescriptor(source, key);
        if (!defined[key]) {
          defined[key] = desc.get ? {
            enumerable: true,
            configurable: true,
            get: resolveSources.bind(sourcesMap[key] = [desc.get.bind(source)])
          } : desc.value !== void 0 ? desc : void 0;
        } else {
          const sources2 = sourcesMap[key];
          if (sources2) {
            if (desc.get) sources2.push(desc.get.bind(source));
            else if (desc.value !== void 0) sources2.push(() => desc.value);
          }
        }
      }
    }
    const target = {};
    const definedKeys = Object.keys(defined);
    for (let i = definedKeys.length - 1; i >= 0; i--) {
      const key = definedKeys[i], desc = defined[key];
      if (desc && desc.get) Object.defineProperty(target, key, desc);
      else target[key] = desc ? desc.value : void 0;
    }
    return target;
  }
  function splitProps(props, ...keys) {
    const len = keys.length;
    if (SUPPORTS_PROXY && $PROXY in props) {
      const blocked = len > 1 ? keys.flat() : keys[0];
      const claimed = /* @__PURE__ */ new Set();
      const res = keys.map((k) => {
        const owned = k.filter((property) => !claimed.has(property) && (claimed.add(property), true));
        return new Proxy({
          get(property) {
            return owned.includes(property) ? props[property] : void 0;
          },
          has(property) {
            return owned.includes(property) && property in props;
          },
          keys() {
            return owned.filter((property) => property in props);
          }
        }, propTraps);
      });
      res.push(new Proxy({
        get(property) {
          return blocked.includes(property) ? void 0 : props[property];
        },
        has(property) {
          return blocked.includes(property) ? false : property in props;
        },
        keys() {
          return Object.keys(props).filter((k) => !blocked.includes(k));
        }
      }, propTraps));
      return res;
    }
    const objects = [];
    for (let i = 0; i <= len; i++) {
      objects[i] = {};
    }
    for (const propName of Object.getOwnPropertyNames(props)) {
      let keyIndex = len;
      for (let i = 0; i < keys.length; i++) {
        if (keys[i].includes(propName)) {
          keyIndex = i;
          break;
        }
      }
      const desc = Object.getOwnPropertyDescriptor(props, propName);
      const isDefaultDesc = !desc.get && !desc.set && desc.enumerable && desc.writable && desc.configurable;
      isDefaultDesc ? objects[keyIndex][propName] = desc.value : Object.defineProperty(objects[keyIndex], propName, desc);
    }
    return objects;
  }
  const narrowedError = (name) => `Stale read from <${name}>.`;
  function For(props) {
    const fallback = "fallback" in props && {
      fallback: () => props.fallback
    };
    return createMemo(mapArray(() => props.each, props.children, fallback || void 0));
  }
  function Show(props) {
    const keyed = props.keyed;
    const conditionValue = createMemo(() => props.when, void 0, void 0);
    const condition = keyed ? conditionValue : createMemo(conditionValue, void 0, {
      equals: (a, b) => !a === !b
    });
    return createMemo(() => {
      const c = condition();
      if (c) {
        const child = props.children;
        const fn = typeof child === "function" && child.length > 0;
        return fn ? untrack(() => child(keyed ? c : () => {
          if (!untrack(condition)) throw narrowedError("Show");
          return conditionValue();
        })) : child;
      }
      return props.fallback;
    }, void 0, void 0);
  }
  const booleans = [
    "allowfullscreen",
    "async",
    "alpha",
    "autofocus",
    "autoplay",
    "checked",
    "controls",
    "default",
    "disabled",
    "formnovalidate",
    "hidden",
    "indeterminate",
    "inert",
    "ismap",
    "loop",
    "multiple",
    "muted",
    "nomodule",
    "novalidate",
    "open",
    "playsinline",
    "readonly",
    "required",
    "reversed",
    "seamless",
    "selected",
    "adauctionheaders",
    "browsingtopics",
    "credentialless",
    "defaultchecked",
    "defaultmuted",
    "defaultselected",
    "defer",
    "disablepictureinpicture",
    "disableremoteplayback",
    "preservespitch",
    "shadowrootclonable",
    "shadowrootcustomelementregistry",
    "shadowrootdelegatesfocus",
    "shadowrootserializable",
    "sharedstoragewritable"
  ];
  const Properties = /* @__PURE__ */ new Set([
    "className",
    "value",
    "readOnly",
    "noValidate",
    "formNoValidate",
    "isMap",
    "noModule",
    "playsInline",
    "adAuctionHeaders",
    "allowFullscreen",
    "browsingTopics",
    "defaultChecked",
    "defaultMuted",
    "defaultSelected",
    "disablePictureInPicture",
    "disableRemotePlayback",
    "preservesPitch",
    "shadowRootClonable",
    "shadowRootCustomElementRegistry",
    "shadowRootDelegatesFocus",
    "shadowRootSerializable",
    "sharedStorageWritable",
    ...booleans
  ]);
  const ChildProperties = /* @__PURE__ */ new Set(["innerHTML", "textContent", "innerText", "children"]);
  const Aliases = /* @__PURE__ */ Object.assign(/* @__PURE__ */ Object.create(null), {
    className: "class",
    htmlFor: "for"
  });
  const PropAliases = /* @__PURE__ */ Object.assign(/* @__PURE__ */ Object.create(null), {
    class: "className",
    novalidate: {
      $: "noValidate",
      FORM: 1
    },
    formnovalidate: {
      $: "formNoValidate",
      BUTTON: 1,
      INPUT: 1
    },
    ismap: {
      $: "isMap",
      IMG: 1
    },
    nomodule: {
      $: "noModule",
      SCRIPT: 1
    },
    playsinline: {
      $: "playsInline",
      VIDEO: 1
    },
    readonly: {
      $: "readOnly",
      INPUT: 1,
      TEXTAREA: 1
    },
    adauctionheaders: {
      $: "adAuctionHeaders",
      IFRAME: 1
    },
    allowfullscreen: {
      $: "allowFullscreen",
      IFRAME: 1
    },
    browsingtopics: {
      $: "browsingTopics",
      IMG: 1
    },
    defaultchecked: {
      $: "defaultChecked",
      INPUT: 1
    },
    defaultmuted: {
      $: "defaultMuted",
      AUDIO: 1,
      VIDEO: 1
    },
    defaultselected: {
      $: "defaultSelected",
      OPTION: 1
    },
    disablepictureinpicture: {
      $: "disablePictureInPicture",
      VIDEO: 1
    },
    disableremoteplayback: {
      $: "disableRemotePlayback",
      AUDIO: 1,
      VIDEO: 1
    },
    preservespitch: {
      $: "preservesPitch",
      AUDIO: 1,
      VIDEO: 1
    },
    shadowrootclonable: {
      $: "shadowRootClonable",
      TEMPLATE: 1
    },
    shadowrootdelegatesfocus: {
      $: "shadowRootDelegatesFocus",
      TEMPLATE: 1
    },
    shadowrootserializable: {
      $: "shadowRootSerializable",
      TEMPLATE: 1
    },
    sharedstoragewritable: {
      $: "sharedStorageWritable",
      IFRAME: 1,
      IMG: 1
    }
  });
  function getPropAlias(prop, tagName) {
    const a = PropAliases[prop];
    return typeof a === "object" ? a[tagName] ? a["$"] : void 0 : a;
  }
  const DelegatedEvents = /* @__PURE__ */ new Set(["beforeinput", "click", "dblclick", "contextmenu", "focusin", "focusout", "input", "keydown", "keyup", "mousedown", "mousemove", "mouseout", "mouseover", "mouseup", "pointerdown", "pointermove", "pointerout", "pointerover", "pointerup", "touchend", "touchmove", "touchstart"]);
  function reconcileArrays(parentNode, a, b) {
    let bLength = b.length, aEnd = a.length, bEnd = bLength, aStart = 0, bStart = 0, after = a[aEnd - 1].nextSibling, map = null;
    while (aStart < aEnd || bStart < bEnd) {
      if (a[aStart] === b[bStart]) {
        aStart++;
        bStart++;
        continue;
      }
      while (a[aEnd - 1] === b[bEnd - 1]) {
        aEnd--;
        bEnd--;
      }
      if (aEnd === aStart) {
        const node = bEnd < bLength ? bStart ? b[bStart - 1].nextSibling : b[bEnd - bStart] : after;
        while (bStart < bEnd) parentNode.insertBefore(b[bStart++], node);
      } else if (bEnd === bStart) {
        while (aStart < aEnd) {
          if (!map || !map.has(a[aStart])) a[aStart].remove();
          aStart++;
        }
      } else if (a[aStart] === b[bEnd - 1] && b[bStart] === a[aEnd - 1]) {
        const node = a[--aEnd].nextSibling;
        parentNode.insertBefore(b[bStart++], a[aStart++].nextSibling);
        parentNode.insertBefore(b[--bEnd], node);
        a[aEnd] = b[bEnd];
      } else {
        if (!map) {
          map = /* @__PURE__ */ new Map();
          let i = bStart;
          while (i < bEnd) map.set(b[i], i++);
        }
        const index = map.get(a[aStart]);
        if (index != null) {
          if (bStart < index && index < bEnd) {
            let i = aStart, sequence = 1, t;
            while (++i < aEnd && i < bEnd) {
              if ((t = map.get(a[i])) == null || t !== index + sequence) break;
              sequence++;
            }
            if (sequence > index - bStart) {
              const node = a[aStart];
              while (bStart < index) parentNode.insertBefore(b[bStart++], node);
            } else parentNode.replaceChild(b[bStart++], a[aStart++]);
          } else aStart++;
        } else a[aStart++].remove();
      }
    }
  }
  const $$EVENTS = "_$DX_DELEGATE";
  function render(code, element, init, options = {}) {
    let disposer;
    createRoot((dispose2) => {
      disposer = dispose2;
      element === document ? code() : insert(element, code(), element.firstChild ? null : void 0, init);
    }, options.owner);
    return () => {
      disposer();
      element.textContent = "";
    };
  }
  function template(html, isImportNode, isSVG, isMathML) {
    let node;
    const create = () => {
      const t = isMathML ? document.createElementNS("http://www.w3.org/1998/Math/MathML", "template") : document.createElement("template");
      t.innerHTML = html;
      return isSVG ? t.content.firstChild.firstChild : isMathML ? t.firstChild : t.content.firstChild;
    };
    const fn = isImportNode ? () => untrack(() => document.importNode(node || (node = create()), true)) : () => (node || (node = create())).cloneNode(true);
    fn.cloneNode = fn;
    return fn;
  }
  function delegateEvents(eventNames, document2 = window.document) {
    const e = document2[$$EVENTS] || (document2[$$EVENTS] = /* @__PURE__ */ new Set());
    for (let i = 0, l = eventNames.length; i < l; i++) {
      const name = eventNames[i];
      if (!e.has(name)) {
        e.add(name);
        document2.addEventListener(name, eventHandler);
      }
    }
  }
  function setAttribute(node, name, value) {
    if (value == null) node.removeAttribute(name);
    else node.setAttribute(name, value);
  }
  function setBoolAttribute(node, name, value) {
    value ? node.setAttribute(name, "") : node.removeAttribute(name);
  }
  function className(node, value) {
    if (value == null) node.removeAttribute("class");
    else node.className = value;
  }
  function addEventListener(node, name, handler, delegate) {
    if (delegate) {
      if (Array.isArray(handler)) {
        node[`$$${name}`] = handler[0];
        node[`$$${name}Data`] = handler[1];
      } else node[`$$${name}`] = handler;
    } else if (Array.isArray(handler)) {
      const handlerFn = handler[0];
      node.addEventListener(name, handler[0] = (e) => handlerFn.call(node, handler[1], e));
    } else node.addEventListener(name, handler, typeof handler !== "function" && handler);
  }
  function classList(node, value, prev = {}) {
    const classKeys = Object.keys(value || {}), prevKeys = Object.keys(prev);
    let i, len;
    for (i = 0, len = prevKeys.length; i < len; i++) {
      const key = prevKeys[i];
      if (!key || key === "undefined" || value[key]) continue;
      toggleClassKey(node, key, false);
      delete prev[key];
    }
    for (i = 0, len = classKeys.length; i < len; i++) {
      const key = classKeys[i], classValue = !!value[key];
      if (!key || key === "undefined" || prev[key] === classValue || !classValue) continue;
      toggleClassKey(node, key, true);
      prev[key] = classValue;
    }
    return prev;
  }
  function style(node, value, prev) {
    if (!value) return prev ? setAttribute(node, "style") : value;
    const nodeStyle = node.style;
    if (typeof value === "string") return nodeStyle.cssText = value;
    typeof prev === "string" && (nodeStyle.cssText = prev = void 0);
    prev || (prev = {});
    value || (value = {});
    let v, s;
    for (s in prev) {
      value[s] == null && nodeStyle.removeProperty(s);
      delete prev[s];
    }
    for (s in value) {
      v = value[s];
      if (v !== prev[s]) {
        nodeStyle.setProperty(s, v);
        prev[s] = v;
      }
    }
    return prev;
  }
  function spread(node, props = {}, isSVG, skipChildren) {
    const prevProps = {};
    createRenderEffect(() => typeof props.ref === "function" && use(props.ref, node));
    createRenderEffect(() => assign(node, props, isSVG, true, prevProps, true));
    return prevProps;
  }
  function use(fn, element, arg) {
    return untrack(() => fn(element, arg));
  }
  function insert(parent, accessor, marker, initial) {
    if (marker !== void 0 && !initial) initial = [];
    if (typeof accessor !== "function") return insertExpression(parent, accessor, initial, marker);
    createRenderEffect((current) => insertExpression(parent, accessor(), current, marker), initial);
  }
  function assign(node, props, isSVG, skipChildren, prevProps = {}, skipRef = false) {
    props || (props = {});
    for (const prop in prevProps) {
      if (!(prop in props)) {
        if (prop === "children") continue;
        prevProps[prop] = assignProp(node, prop, null, prevProps[prop], isSVG, skipRef, props);
      }
    }
    for (const prop in props) {
      if (prop === "children") {
        continue;
      }
      const value = props[prop];
      prevProps[prop] = assignProp(node, prop, value, prevProps[prop], isSVG, skipRef, props);
    }
  }
  function toPropertyName(name) {
    return name.toLowerCase().replace(/-([a-z])/g, (_, w) => w.toUpperCase());
  }
  function toggleClassKey(node, key, value) {
    const classNames = key.trim().split(/\s+/);
    for (let i = 0, nameLen = classNames.length; i < nameLen; i++) node.classList.toggle(classNames[i], value);
  }
  function assignProp(node, prop, value, prev, isSVG, skipRef, props) {
    let isCE, isProp, isChildProp, propAlias, forceProp;
    if (prop === "style") return style(node, value, prev);
    if (prop === "classList") return classList(node, value, prev);
    if (value === prev) return prev;
    if (prop === "ref") {
      if (!skipRef) value(node);
    } else if (prop.slice(0, 3) === "on:") {
      const e = prop.slice(3);
      prev && node.removeEventListener(e, prev, typeof prev !== "function" && prev);
      value && node.addEventListener(e, value, typeof value !== "function" && value);
    } else if (prop.slice(0, 10) === "oncapture:") {
      const e = prop.slice(10);
      prev && node.removeEventListener(e, prev, true);
      value && node.addEventListener(e, value, true);
    } else if (prop.slice(0, 2) === "on") {
      const name = prop.slice(2).toLowerCase();
      const delegate = DelegatedEvents.has(name);
      if (!delegate && prev) {
        const h = Array.isArray(prev) ? prev[0] : prev;
        node.removeEventListener(name, h);
      }
      if (delegate || value) {
        addEventListener(node, name, value, delegate);
        delegate && delegateEvents([name]);
      }
    } else if (prop.slice(0, 5) === "attr:") {
      setAttribute(node, prop.slice(5), value);
    } else if (prop.slice(0, 5) === "bool:") {
      setBoolAttribute(node, prop.slice(5), value);
    } else if ((forceProp = prop.slice(0, 5) === "prop:") || (isChildProp = ChildProperties.has(prop)) || ((propAlias = getPropAlias(prop, node.tagName)) || (isProp = Properties.has(prop))) || (isCE = node.nodeName.includes("-") || "is" in props)) {
      if (forceProp) {
        prop = prop.slice(5);
        isProp = true;
      }
      if (prop === "class" || prop === "className") className(node, value);
      else if (isCE && !isProp && !isChildProp) node[toPropertyName(prop)] = value;
      else if ((prop === "value" || prop === "defaultValue") && (node.nodeName === "INPUT" || node.nodeName === "TEXTAREA"))
        node[propAlias || prop] = value ?? "";
      else node[propAlias || prop] = value;
    } else {
      setAttribute(node, Aliases[prop] || prop, value);
    }
    return value;
  }
  function eventHandler(e) {
    let node = e.target;
    const key = `$$${e.type}`;
    const oriTarget = e.target;
    const oriCurrentTarget = e.currentTarget;
    const retarget = (value) => Object.defineProperty(e, "target", {
      configurable: true,
      value
    });
    const handleNode = () => {
      const handler = node[key];
      if (handler && !node.disabled) {
        const data = node[`${key}Data`];
        data !== void 0 ? handler.call(node, data, e) : handler.call(node, e);
        if (e.cancelBubble) return;
      }
      node.host && typeof node.host !== "string" && !node.host._$host && node.contains(e.target) && retarget(node.host);
      return true;
    };
    const walkUpTree = () => {
      while (handleNode() && (node = node._$host || node.parentNode || node.host)) ;
    };
    Object.defineProperty(e, "currentTarget", {
      configurable: true,
      get() {
        return node || document;
      }
    });
    try {
      if (e.composedPath) {
        const path = e.composedPath();
        retarget(path[0]);
        for (let i = 0; i < path.length - 2; i++) {
          node = path[i];
          if (!handleNode()) break;
          if (node._$host) {
            node = node._$host;
            walkUpTree();
            break;
          }
          if (node.parentNode === oriCurrentTarget) {
            break;
          }
        }
      } else walkUpTree();
      retarget(oriTarget);
    } finally {
      e = node = null;
    }
  }
  function insertExpression(parent, value, current, marker, unwrapArray) {
    while (typeof current === "function") current = current();
    if (value === current) return current;
    const t = typeof value, multi = marker !== void 0;
    parent = multi && current[0] && current[0].parentNode || parent;
    if (t === "string" || t === "number") {
      if (t === "number") {
        value = value.toString();
        if (value === current) return current;
      }
      if (multi) {
        let node = current[0];
        if (node && node.nodeType === 3) {
          node.data !== value && (node.data = value);
        } else node = document.createTextNode(value);
        current = cleanChildren(parent, current, marker, node);
      } else {
        if (current !== "" && typeof current === "string") {
          current = parent.firstChild.data = value;
        } else current = parent.textContent = value;
      }
    } else if (value == null || t === "boolean") {
      current = cleanChildren(parent, current, marker);
    } else if (t === "function") {
      createRenderEffect(() => {
        let v = value();
        while (typeof v === "function") v = v();
        current = insertExpression(parent, v, current, marker);
      });
      return () => current;
    } else if (Array.isArray(value)) {
      const array = [];
      const currentArray = current && Array.isArray(current);
      if (normalizeIncomingArray(array, value, current, unwrapArray)) {
        createRenderEffect(() => current = insertExpression(parent, array, current, marker, true));
        return () => current;
      }
      if (array.length === 0) {
        current = cleanChildren(parent, current, marker);
        if (multi) return current;
      } else if (currentArray) {
        if (current.length === 0) {
          appendNodes(parent, array, marker);
        } else reconcileArrays(parent, current, array);
      } else {
        current && cleanChildren(parent);
        appendNodes(parent, array);
      }
      current = array;
    } else if (value.nodeType) {
      if (Array.isArray(current)) {
        if (multi) return current = cleanChildren(parent, current, marker, value);
        cleanChildren(parent, current, null, value);
      } else if (current == null || current === "" || !parent.firstChild) {
        parent.appendChild(value);
      } else parent.replaceChild(value, parent.firstChild);
      current = value;
    } else ;
    return current;
  }
  function normalizeIncomingArray(normalized, array, current, unwrap) {
    let dynamic = false;
    for (let i = 0, len = array.length; i < len; i++) {
      let item = array[i], prev = current && current[normalized.length], t;
      if (item == null || item === true || item === false) ;
      else if ((t = typeof item) === "object" && item.nodeType) {
        normalized.push(item);
      } else if (Array.isArray(item)) {
        dynamic = normalizeIncomingArray(normalized, item, prev) || dynamic;
      } else if (t === "function") {
        if (unwrap) {
          while (typeof item === "function") item = item();
          dynamic = normalizeIncomingArray(normalized, Array.isArray(item) ? item : [item], Array.isArray(prev) ? prev : [prev]) || dynamic;
        } else {
          normalized.push(item);
          dynamic = true;
        }
      } else {
        const value = String(item);
        if (prev && prev.nodeType === 3 && prev.data === value) normalized.push(prev);
        else normalized.push(document.createTextNode(value));
      }
    }
    return dynamic;
  }
  function appendNodes(parent, array, marker = null) {
    for (let i = 0, len = array.length; i < len; i++) parent.insertBefore(array[i], marker);
  }
  function cleanChildren(parent, current, marker, replacement) {
    if (marker === void 0) return parent.textContent = "";
    const node = replacement || document.createTextNode("");
    if (current.length) {
      let inserted = false;
      for (let i = current.length - 1; i >= 0; i--) {
        const el = current[i];
        if (node !== el) {
          const isParent = el.parentNode === parent;
          if (!inserted && !i) isParent ? parent.replaceChild(node, el) : parent.insertBefore(node, marker);
          else isParent && el.remove();
        } else inserted = true;
      }
    } else parent.insertBefore(node, marker);
    return [node];
  }
  const SVG_NAMESPACE = "http://www.w3.org/2000/svg";
  function createElement(tagName, isSVG = false, is = void 0) {
    return isSVG ? document.createElementNS(SVG_NAMESPACE, tagName) : document.createElement(tagName, {
      is
    });
  }
  function Portal(props) {
    const {
      useShadow
    } = props, marker = document.createTextNode(""), mount = () => props.mount || document.body, owner = getOwner();
    let content;
    createEffect(() => {
      content || (content = runWithOwner(owner, () => createMemo(() => props.children)));
      const el = mount();
      if (el instanceof HTMLHeadElement) {
        const [clean, setClean] = createSignal(false);
        const cleanup = () => setClean(true);
        createRoot((dispose2) => insert(el, () => !clean() ? content() : dispose2(), null));
        onCleanup(cleanup);
      } else {
        const container = createElement(props.isSVG ? "g" : "div", props.isSVG), renderRoot = useShadow && container.attachShadow ? container.attachShadow({
          mode: "open"
        }) : container;
        Object.defineProperty(container, "_$host", {
          get() {
            return marker.parentNode;
          },
          configurable: true
        });
        insert(renderRoot, content);
        el.appendChild(container);
        props.ref && props.ref(container);
        onCleanup(() => el.contains(container) && el.removeChild(container));
      }
    }, void 0, {
      render: true
    });
    return marker;
  }
  const DEFAULT_LOGO_SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 502.4 502.4"><polygon fill="#707F7D" points="125.6,467.2 0,251.2 125.6,35.2 376.8,35.2 502.4,251.2 376.8,467.2"/><polygon fill="#617270" points="125.6,467.2 0,251.2 219.2,180.8 376.8,35.2 502.4,251.2 350.4,427.2"/></svg>';
  const DEFAULT_BRAND_LOGO = `data:image/svg+xml,${encodeURIComponent(DEFAULT_LOGO_SVG)}`;
  const DEFAULT_BRANDING = {
    title: "r3panel",
    description: "rock-style control panel",
    logo: DEFAULT_BRAND_LOGO
  };
  const [branding] = createSignal(DEFAULT_BRANDING);
  var _tmpl$$3 = /* @__PURE__ */ template(`<img alt aria-hidden=true>`);
  function Logo(props) {
    return (() => {
      var _el$ = _tmpl$$3();
      setAttribute(_el$, "draggable", false);
      createRenderEffect((_p$) => {
        var _v$ = props.class, _v$2 = branding().logo;
        _v$ !== _p$.e && className(_el$, _p$.e = _v$);
        _v$2 !== _p$.t && setAttribute(_el$, "src", _p$.t = _v$2);
        return _p$;
      }, {
        e: void 0,
        t: void 0
      });
      return _el$;
    })();
  }
  const MD5_K = new Uint32Array([
    3614090360,
    3905402710,
    606105819,
    3250441966,
    4118548399,
    1200080426,
    2821735955,
    4249261313,
    1770035416,
    2336552879,
    4294925233,
    2304563134,
    1804603682,
    4254626195,
    2792965006,
    1236535329,
    4129170786,
    3225465664,
    643717713,
    3921069994,
    3593408605,
    38016083,
    3634488961,
    3889429448,
    568446438,
    3275163606,
    4107603335,
    1163531501,
    2850285829,
    4243563512,
    1735328473,
    2368359562,
    4294588738,
    2272392833,
    1839030562,
    4259657740,
    2763975236,
    1272893353,
    4139469664,
    3200236656,
    681279174,
    3936430074,
    3572445317,
    76029189,
    3654602809,
    3873151461,
    530742520,
    3299628645,
    4096336452,
    1126891415,
    2878612391,
    4237533241,
    1700485571,
    2399980690,
    4293915773,
    2240044497,
    1873313359,
    4264355552,
    2734768916,
    1309151649,
    4149444226,
    3174756917,
    718787259,
    3951481745
  ]);
  const MD5_S = [
    7,
    12,
    17,
    22,
    7,
    12,
    17,
    22,
    7,
    12,
    17,
    22,
    7,
    12,
    17,
    22,
    5,
    9,
    14,
    20,
    5,
    9,
    14,
    20,
    5,
    9,
    14,
    20,
    5,
    9,
    14,
    20,
    4,
    11,
    16,
    23,
    4,
    11,
    16,
    23,
    4,
    11,
    16,
    23,
    4,
    11,
    16,
    23,
    6,
    10,
    15,
    21,
    6,
    10,
    15,
    21,
    6,
    10,
    15,
    21,
    6,
    10,
    15,
    21
  ];
  function rotateLeft(value, count) {
    return value << count | value >>> 32 - count;
  }
  function md5Hex(input) {
    const bytes = new TextEncoder().encode(input);
    const paddedLength = (bytes.length + 8 >> 6) + 1 << 6;
    const buffer = new Uint8Array(paddedLength);
    buffer.set(bytes);
    buffer[bytes.length] = 128;
    const view = new DataView(buffer.buffer);
    const bitLength = bytes.length * 8;
    view.setUint32(paddedLength - 8, bitLength >>> 0, true);
    view.setUint32(paddedLength - 4, Math.floor(bitLength / 4294967296), true);
    let a0 = 1732584193;
    let b0 = 4023233417;
    let c0 = 2562383102;
    let d0 = 271733878;
    const words = new Uint32Array(16);
    for (let offset = 0; offset < paddedLength; offset += 64) {
      for (let index = 0; index < 16; index += 1) {
        words[index] = view.getUint32(offset + index * 4, true);
      }
      let a = a0;
      let b = b0;
      let c = c0;
      let d = d0;
      for (let index = 0; index < 64; index += 1) {
        let f;
        let g;
        if (index < 16) {
          f = b & c | ~b & d;
          g = index;
        } else if (index < 32) {
          f = d & b | ~d & c;
          g = (5 * index + 1) % 16;
        } else if (index < 48) {
          f = b ^ c ^ d;
          g = (3 * index + 5) % 16;
        } else {
          f = c ^ (b | ~d);
          g = 7 * index % 16;
        }
        const sum = a + f + (MD5_K[index] ?? 0) + (words[g] ?? 0) >>> 0;
        a = d;
        d = c;
        c = b;
        b = b + rotateLeft(sum, MD5_S[index] ?? 0) >>> 0;
      }
      a0 = a0 + a >>> 0;
      b0 = b0 + b >>> 0;
      c0 = c0 + c >>> 0;
      d0 = d0 + d >>> 0;
    }
    const result = new Uint8Array(16);
    const output = new DataView(result.buffer);
    output.setUint32(0, a0, true);
    output.setUint32(4, b0, true);
    output.setUint32(8, c0, true);
    output.setUint32(12, d0, true);
    return Array.from(result, (byte) => byte.toString(16).padStart(2, "0")).join("");
  }
  function gravatarUrl(email, size = 64) {
    const normalized = email.trim().toLowerCase();
    if (!normalized) return "";
    return `https://secure.gravatar.com/avatar/${md5Hex(normalized)}?d=identicon&s=${size}&r=g`;
  }
  var _tmpl$$2 = /* @__PURE__ */ template(`<span aria-hidden=true>`), _tmpl$2$1 = /* @__PURE__ */ template(`<img alt loading=lazy referrerpolicy=no-referrer>`, true, false, false);
  function Avatar(props) {
    const [failed, setFailed] = createSignal(false);
    const initial = () => (props.name.trim().slice(0, 1) || "?").toUpperCase();
    const source = () => props.email && !failed() ? gravatarUrl(props.email, props.size === "lg" ? 80 : 64) : "";
    createEffect(on(() => props.email, () => setFailed(false)));
    return (() => {
      var _el$ = _tmpl$$2();
      insert(_el$, createComponent(Show, {
        get when() {
          return source();
        },
        get fallback() {
          return initial();
        },
        children: (url) => (() => {
          var _el$2 = _tmpl$2$1();
          _el$2.addEventListener("error", () => setFailed(true));
          createRenderEffect(() => setAttribute(_el$2, "src", url()));
          return _el$2;
        })()
      }));
      createRenderEffect(() => className(_el$, `user-avatar${props.size === "lg" ? " user-avatar-lg" : ""}`));
      return _el$;
    })();
  }
  var _tmpl$$1 = /* @__PURE__ */ template(`<button><span>`);
  function Button(props) {
    const [local, rest] = splitProps(props, ["variant", "size", "loading", "icon", "class", "disabled", "children"]);
    const classes = () => ["btn", `btn-${local.variant ?? "secondary"}`, local.size === "sm" ? "btn-sm" : "", local.class ?? ""].filter(Boolean).join(" ");
    return (() => {
      var _el$ = _tmpl$$1(), _el$2 = _el$.firstChild;
      spread(_el$, mergeProps(rest, {
        get ["class"]() {
          return classes();
        },
        get disabled() {
          return local.disabled || local.loading;
        }
      }), false);
      insert(_el$2, () => local.icon, null);
      insert(_el$2, () => local.children, null);
      createRenderEffect(() => className(_el$2, `btn-content${local.loading ? " btn-loading" : ""}`));
      return _el$;
    })();
  }
  var _tmpl$6$1 = /* @__PURE__ */ template(`<span>`), _tmpl$17$1 = /* @__PURE__ */ template(`<div class=tab-bar role=tablist>`), _tmpl$18$1 = /* @__PURE__ */ template(`<span class=tab-badge>`), _tmpl$19$1 = /* @__PURE__ */ template(`<button type=button role=tab>`);
  function Badge(props) {
    return (() => {
      var _el$7 = _tmpl$6$1();
      insert(_el$7, () => props.children);
      createRenderEffect(() => className(_el$7, `badge badge-${props.tone ?? "neutral"}`));
      return _el$7;
    })();
  }
  function TabBar(props) {
    return (() => {
      var _el$26 = _tmpl$17$1();
      insert(_el$26, createComponent(For, {
        get each() {
          return props.tabs;
        },
        children: (tab) => (() => {
          var _el$27 = _tmpl$19$1();
          _el$27.$$click = () => props.onSelect(tab.id);
          insert(_el$27, () => tab.icon, null);
          insert(_el$27, () => tab.label, null);
          insert(_el$27, createComponent(Show, {
            get when() {
              return tab.badge !== void 0;
            },
            get children() {
              var _el$28 = _tmpl$18$1();
              insert(_el$28, () => tab.badge);
              return _el$28;
            }
          }), null);
          createRenderEffect((_p$) => {
            var _v$ = props.active === tab.id, _v$2 = `tab${props.active === tab.id ? " tab-active" : ""}`;
            _v$ !== _p$.e && setAttribute(_el$27, "aria-selected", _p$.e = _v$);
            _v$2 !== _p$.t && className(_el$27, _p$.t = _v$2);
            return _p$;
          }, {
            e: void 0,
            t: void 0
          });
          return _el$27;
        })()
      }));
      return _el$26;
    })();
  }
  delegateEvents(["click"]);
  var _tmpl$ = /* @__PURE__ */ template(`<svg viewBox="0 0 16 16"fill=none aria-hidden=true><rect x=2 y=2.5 width=12 height=11 rx=2 stroke=currentColor stroke-width=1.6></rect><path d="M6 2.5v11"stroke=currentColor stroke-width=1.6>`), _tmpl$2 = /* @__PURE__ */ template(`<svg viewBox="0 0 16 16"fill=none aria-hidden=true><path d="m4 6 4 4 4-4"stroke=currentColor stroke-width=1.7 stroke-linecap=round stroke-linejoin=round>`), _tmpl$3 = /* @__PURE__ */ template(`<svg viewBox="0 0 16 16"fill=none aria-hidden=true><circle cx=7 cy=7 r=4.2 stroke=currentColor stroke-width=1.6></circle><path d="m10.2 10.2 3.3 3.3"stroke=currentColor stroke-width=1.6 stroke-linecap=round>`), _tmpl$4 = /* @__PURE__ */ template(`<svg viewBox="0 0 16 16"fill=none aria-hidden=true><path d="M13 8a5 5 0 1 1-1.4-3.5M13 2.5V5h-2.5"stroke=currentColor stroke-width=1.6 stroke-linecap=round stroke-linejoin=round>`), _tmpl$5 = /* @__PURE__ */ template(`<div class="header-menu r3-dropdown-menu"role=listbox>`), _tmpl$6 = /* @__PURE__ */ template(`<div><button type=button class="input r3-dropdown-button"aria-haspopup=listbox><span class=r3-dropdown-value></span><span class=r3-dropdown-chevron>`), _tmpl$7 = /* @__PURE__ */ template(`<div class="user-menu-role-label r3-dropdown-group">`), _tmpl$8 = /* @__PURE__ */ template(`<button type=button role=option>`), _tmpl$9 = /* @__PURE__ */ template(`<a class=menu-item target=_blank rel="noreferrer noopener">♥ Donate to Adminer`), _tmpl$0 = /* @__PURE__ */ template(`<div class="header-menu user-menu-panel"role=menu><div class=user-menu-divider aria-hidden=true>`), _tmpl$1 = /* @__PURE__ */ template(`<div class="user-menu r3-user-menu"><button type=button class=user-menu-trigger aria-haspopup=menu><span class=user-menu-copy><span class=user-menu-name></span></span><span class=user-menu-chevron>`), _tmpl$10 = /* @__PURE__ */ template(`<div class=r3-dropdown-row><span class=user-menu-role-label>Language`), _tmpl$11 = /* @__PURE__ */ template(`<a>`), _tmpl$12 = /* @__PURE__ */ template(`<span class=r3-new-ellipsis aria-hidden=true>…`), _tmpl$13 = /* @__PURE__ */ template(`<div class=r3-new-menu-list role=menu>`), _tmpl$14 = /* @__PURE__ */ template(`<div class=r3-new-menu>`), _tmpl$15 = /* @__PURE__ */ template(`<div class=r3-sidebar-empty>`), _tmpl$16 = /* @__PURE__ */ template(`<div class="r3-sidebar-section r3-sidebar-logins"><button type=button class=r3-sidebar-section-toggle><span>Logins</span></button><div class=r3-sidebar-section-body>`), _tmpl$17 = /* @__PURE__ */ template(`<aside id=r3-sidebar class=r3-sidebar aria-label="Database navigation"><div class=r3-sidebar-tools><div class=r3-sidebar-search><span class=r3-sidebar-search-icon aria-hidden=true></span><input type=search placeholder="Search tables"aria-label="Search tables"></div></div><div class=r3-sidebar-section><button type=button class=r3-sidebar-section-toggle><span>Tables</span></button><div class=r3-sidebar-section-body><div>`), _tmpl$18 = /* @__PURE__ */ template(`<span aria-hidden=true>‹`), _tmpl$19 = /* @__PURE__ */ template(`<span aria-hidden=true>›`), _tmpl$20 = /* @__PURE__ */ template(`<div class=r3-data-pagination><span class=r3-pagination-info></span><div class=r3-pagination-controls><label class=r3-page-size>Rows per page<select aria-label="Rows per page"><option value=25>25</option><option value=50>50</option><option value=100>100</option></select></label><span class=r3-page-nav><span class=r3-page-numbers>`), _tmpl$21 = /* @__PURE__ */ template(`<span class=r3-page-ellipsis>…`), _tmpl$22 = /* @__PURE__ */ template(`<div class=r3-section-tabs-host role=tablist aria-label="Table structure sections">`), _tmpl$23 = /* @__PURE__ */ template(`<header class=r3-adminer-header><div class=r3-header-inner><div class=r3-header-left><span class="header-brand r3-brand"aria-label="r3panel Adminer"><span class=brand-mark></span><span class=brand-copy><strong class=brand-title></strong><span class=brand-description>Adminer</span></span></span></div><div class=r3-header-right>`), _tmpl$24 = /* @__PURE__ */ template(`<div class=r3-db-picker><span class=r3-db-label>Database:`), _tmpl$25 = /* @__PURE__ */ template(`<div class="login-screen r3-login-shell"><div class=r3-login-panel><div class=login-brand aria-label="r3panel Adminer"><span class="brand-mark login-brand-mark"></span><div><h1></h1><p>Adminer database manager</p></div></div><div class=r3-login-content>`), _tmpl$26 = /* @__PURE__ */ template(`<div class=r3-adminer><div class=r3-adminer-body><div class=r3-sidebar-backdrop></div><main class=r3-adminer-main><div class=r3-pagebar></div><div class=r3-content-slot></div></main></div><div class=r3-native-forms hidden>`);
  function SidebarIcon() {
    return _tmpl$();
  }
  function ChevronIcon() {
    return _tmpl$2();
  }
  function SearchIcon() {
    return _tmpl$3();
  }
  function RefreshIcon() {
    return _tmpl$4();
  }
  function readOptions(select, skipEmpty = false) {
    const result = [];
    for (const child of Array.from(select.children)) {
      if (child instanceof HTMLOptGroupElement) {
        for (const option of Array.from(child.children)) {
          if (!(option instanceof HTMLOptionElement)) continue;
          if (skipEmpty && option.value === "") continue;
          result.push({
            value: option.value,
            label: (option.textContent || "").trim() || option.value,
            group: child.label
          });
        }
      } else if (child instanceof HTMLOptionElement) {
        if (skipEmpty && child.value === "") continue;
        result.push({
          value: child.value,
          label: (child.textContent || "").trim() || child.value
        });
      }
    }
    return result;
  }
  function Dropdown(props) {
    const [open, setOpen] = createSignal(false);
    let wrap;
    onMount(() => {
      const onDocClick = (event) => {
        if (!wrap.contains(event.target)) setOpen(false);
      };
      const onKey = (event) => {
        if (event.key === "Escape") setOpen(false);
      };
      document.addEventListener("click", onDocClick);
      document.addEventListener("keydown", onKey);
      onCleanup(() => {
        document.removeEventListener("click", onDocClick);
        document.removeEventListener("keydown", onKey);
      });
    });
    const currentLabel = () => {
      const found = props.options.find((option) => option.value === props.value);
      return found ? found.label : props.placeholder || "Select";
    };
    let lastGroup = "";
    return (() => {
      var _el$5 = _tmpl$6(), _el$6 = _el$5.firstChild, _el$7 = _el$6.firstChild, _el$8 = _el$7.nextSibling;
      var _ref$ = wrap;
      typeof _ref$ === "function" ? use(_ref$, _el$5) : wrap = _el$5;
      _el$6.$$click = (event) => {
        event.stopPropagation();
        setOpen(!open());
      };
      insert(_el$7, currentLabel);
      insert(_el$8, createComponent(ChevronIcon, {}));
      insert(_el$5, createComponent(Show, {
        get when() {
          return open();
        },
        get children() {
          var _el$9 = _tmpl$5();
          _el$9.$$click = (event) => event.stopPropagation();
          insert(_el$9, createComponent(For, {
            get each() {
              return props.options;
            },
            children: (option) => {
              const hasGroup = Boolean(option.group);
              const showGroup = hasGroup && option.group !== lastGroup;
              if (hasGroup && showGroup) lastGroup = option.group || "";
              if (!hasGroup) lastGroup = "";
              return [createComponent(Show, {
                when: showGroup,
                get children() {
                  var _el$0 = _tmpl$7();
                  insert(_el$0, () => option.group);
                  return _el$0;
                }
              }), (() => {
                var _el$1 = _tmpl$8();
                _el$1.$$click = () => {
                  setOpen(false);
                  if (option.value !== props.value) props.onChange(option.value);
                };
                insert(_el$1, () => option.label);
                createRenderEffect((_p$) => {
                  var _v$4 = `menu-item r3-dropdown-option${option.value === props.value ? " selected" : ""}`, _v$5 = option.value === props.value ? "true" : "false";
                  _v$4 !== _p$.e && className(_el$1, _p$.e = _v$4);
                  _v$5 !== _p$.t && setAttribute(_el$1, "aria-selected", _p$.t = _v$5);
                  return _p$;
                }, {
                  e: void 0,
                  t: void 0
                });
                return _el$1;
              })()];
            }
          }));
          return _el$9;
        }
      }), null);
      createRenderEffect((_p$) => {
        var _v$ = `r3-dropdown${props.class ? ` ${props.class}` : ""}${open() ? " open" : ""}`, _v$2 = open() ? "true" : "false", _v$3 = props.ariaLabel;
        _v$ !== _p$.e && className(_el$5, _p$.e = _v$);
        _v$2 !== _p$.t && setAttribute(_el$6, "aria-expanded", _p$.t = _v$2);
        _v$3 !== _p$.a && setAttribute(_el$6, "aria-label", _p$.a = _v$3);
        return _p$;
      }, {
        e: void 0,
        t: void 0,
        a: void 0
      });
      return _el$5;
    })();
  }
  function NativeSelectPicker(props) {
    const options = readOptions(props.select, props.skipEmpty);
    const [value, setValue] = createSignal(props.select.value);
    const choose = (next) => {
      if (next === value()) return;
      setValue(next);
      props.select.value = next;
      props.select.dispatchEvent(new Event("change", {
        bubbles: true
      }));
    };
    return createComponent(Dropdown, {
      options,
      get value() {
        return value();
      },
      get placeholder() {
        return props.placeholder;
      },
      get ariaLabel() {
        return props.label;
      },
      get ["class"]() {
        return props.class;
      },
      onChange: choose
    });
  }
  function UserMenu(props) {
    const [open, setOpen] = createSignal(false);
    let wrap;
    onMount(() => {
      const onDocClick = (event) => {
        if (!wrap.contains(event.target)) setOpen(false);
      };
      const onKey = (event) => {
        if (event.key === "Escape") setOpen(false);
      };
      document.addEventListener("click", onDocClick);
      document.addEventListener("keydown", onKey);
      onCleanup(() => {
        document.removeEventListener("click", onDocClick);
        document.removeEventListener("keydown", onKey);
      });
    });
    const username = () => props.model.username || "Account";
    return (() => {
      var _el$10 = _tmpl$1(), _el$11 = _el$10.firstChild, _el$12 = _el$11.firstChild, _el$13 = _el$12.firstChild, _el$14 = _el$12.nextSibling;
      var _ref$2 = wrap;
      typeof _ref$2 === "function" ? use(_ref$2, _el$10) : wrap = _el$10;
      _el$11.$$click = (event) => {
        event.stopPropagation();
        setOpen(!open());
      };
      insert(_el$11, createComponent(Avatar, {
        get name() {
          return username();
        }
      }), _el$12);
      insert(_el$13, username);
      insert(_el$14, createComponent(ChevronIcon, {}));
      insert(_el$10, createComponent(Show, {
        get when() {
          return open();
        },
        get children() {
          var _el$15 = _tmpl$0(), _el$16 = _el$15.firstChild;
          _el$15.$$click = (event) => event.stopPropagation();
          insert(_el$15, createComponent(Show, {
            get when() {
              return props.model.langSelect;
            },
            children: (select) => (() => {
              var _el$18 = _tmpl$10();
              _el$18.firstChild;
              insert(_el$18, createComponent(NativeSelectPicker, {
                get select() {
                  return select();
                },
                label: "Language",
                "class": "r3-lang-picker"
              }), null);
              return _el$18;
            })()
          }), _el$16);
          insert(_el$15, createComponent(Show, {
            get when() {
              return props.model.donationHref;
            },
            get children() {
              var _el$17 = _tmpl$9();
              createRenderEffect(() => setAttribute(_el$17, "href", props.model.donationHref));
              return _el$17;
            }
          }), null);
          return _el$15;
        }
      }), null);
      createRenderEffect(() => setAttribute(_el$11, "aria-expanded", open() ? "true" : "false"));
      return _el$10;
    })();
  }
  function Sidebar(props) {
    const [query, setQuery] = createSignal("");
    const [shown, setShown] = createSignal(props.model.tableCount);
    const [tablesCollapsed, setTablesCollapsed] = createSignal(false);
    const [loginsCollapsed, setLoginsCollapsed] = createSignal(false);
    const [actionsOpen, setActionsOpen] = createSignal(false);
    let actionsWrap;
    let tablesHost;
    let loginsHost;
    onMount(() => {
      if (props.model.tables) {
        tablesHost.appendChild(props.model.tables);
        props.model.tables.hidden = props.model.tableCount === 0;
      }
      if (props.model.logins) loginsHost.appendChild(props.model.logins);
      const onDocClick = (event) => {
        if (!actionsWrap.contains(event.target)) setActionsOpen(false);
      };
      const onKey = (event) => {
        if (event.key === "Escape") setActionsOpen(false);
      };
      document.addEventListener("click", onDocClick);
      document.addEventListener("keydown", onKey);
      onCleanup(() => {
        document.removeEventListener("click", onDocClick);
        document.removeEventListener("keydown", onKey);
      });
    });
    const filterTables = (value) => {
      setQuery(value);
      if (!props.model.tables) {
        setShown(0);
        return;
      }
      const needle = value.trim().toLowerCase();
      let count = 0;
      for (const item of Array.from(props.model.tables.querySelectorAll("li"))) {
        const match = !needle || (item.textContent || "").toLowerCase().includes(needle);
        item.hidden = !match;
        if (match) count++;
      }
      setShown(count);
    };
    const emptyText = () => {
      if (props.model.tableCount === 0) return "No tables in this database.";
      if (shown() === 0) return "No matching tables.";
      return "";
    };
    const renderAction = (action) => (() => {
      var _el$20 = _tmpl$11();
      _el$20.$$click = () => setActionsOpen(false);
      insert(_el$20, () => action.label);
      createRenderEffect((_p$) => {
        var _v$6 = `r3-action-link r3-action-${action.kind}`, _v$7 = action.href;
        _v$6 !== _p$.e && className(_el$20, _p$.e = _v$6);
        _v$7 !== _p$.t && setAttribute(_el$20, "href", _p$.t = _v$7);
        return _p$;
      }, {
        e: void 0,
        t: void 0
      });
      return _el$20;
    })();
    return (() => {
      var _el$21 = _tmpl$17(), _el$22 = _el$21.firstChild, _el$23 = _el$22.firstChild, _el$24 = _el$23.firstChild, _el$25 = _el$24.nextSibling, _el$29 = _el$22.nextSibling, _el$30 = _el$29.firstChild;
      _el$30.firstChild;
      var _el$32 = _el$30.nextSibling, _el$33 = _el$32.firstChild;
      insert(_el$24, createComponent(SearchIcon, {}));
      _el$25.$$input = (event) => filterTables(event.currentTarget.value);
      insert(_el$23, createComponent(Button, {
        type: "button",
        variant: "ghost",
        size: "sm",
        "class": "r3-icon-button r3-sidebar-refresh",
        title: "Refresh",
        "aria-label": "Refresh",
        get icon() {
          return createComponent(RefreshIcon, {});
        },
        onClick: () => location.reload()
      }), null);
      insert(_el$23, createComponent(Show, {
        get when() {
          return props.model.actions.length > 0;
        },
        get children() {
          var _el$26 = _tmpl$14();
          var _ref$3 = actionsWrap;
          typeof _ref$3 === "function" ? use(_ref$3, _el$26) : actionsWrap = _el$26;
          insert(_el$26, createComponent(Button, {
            type: "button",
            variant: "ghost",
            size: "sm",
            "class": "r3-new-button",
            "aria-haspopup": "menu",
            get ["aria-expanded"]() {
              return actionsOpen() ? "true" : "false";
            },
            "aria-label": "More actions",
            title: "Actions",
            onClick: (event) => {
              event.stopPropagation();
              setActionsOpen(!actionsOpen());
            },
            get children() {
              return _tmpl$12();
            }
          }), null);
          insert(_el$26, createComponent(Show, {
            get when() {
              return actionsOpen();
            },
            get children() {
              var _el$28 = _tmpl$13();
              insert(_el$28, createComponent(For, {
                get each() {
                  return props.model.actions;
                },
                children: (action) => renderAction(action)
              }));
              return _el$28;
            }
          }), null);
          return _el$26;
        }
      }), null);
      _el$30.$$click = () => setTablesCollapsed(!tablesCollapsed());
      insert(_el$30, createComponent(Badge, {
        tone: "neutral",
        get children() {
          return props.model.tableCount;
        }
      }), null);
      var _ref$4 = tablesHost;
      typeof _ref$4 === "function" ? use(_ref$4, _el$33) : tablesHost = _el$33;
      insert(_el$32, createComponent(Show, {
        get when() {
          return emptyText();
        },
        get children() {
          var _el$34 = _tmpl$15();
          insert(_el$34, emptyText);
          return _el$34;
        }
      }), null);
      insert(_el$21, createComponent(Show, {
        get when() {
          return props.model.logins;
        },
        get children() {
          var _el$35 = _tmpl$16(), _el$36 = _el$35.firstChild, _el$37 = _el$36.nextSibling;
          _el$36.$$click = () => setLoginsCollapsed(!loginsCollapsed());
          var _ref$5 = loginsHost;
          typeof _ref$5 === "function" ? use(_ref$5, _el$37) : loginsHost = _el$37;
          createRenderEffect((_p$) => {
            var _v$8 = loginsCollapsed() ? "false" : "true", _v$9 = loginsCollapsed();
            _v$8 !== _p$.e && setAttribute(_el$36, "aria-expanded", _p$.e = _v$8);
            _v$9 !== _p$.t && (_el$37.hidden = _p$.t = _v$9);
            return _p$;
          }, {
            e: void 0,
            t: void 0
          });
          return _el$35;
        }
      }), null);
      createRenderEffect((_p$) => {
        var _v$0 = tablesCollapsed() ? "false" : "true", _v$1 = tablesCollapsed();
        _v$0 !== _p$.e && setAttribute(_el$30, "aria-expanded", _p$.e = _v$0);
        _v$1 !== _p$.t && (_el$32.hidden = _p$.t = _v$1);
        return _p$;
      }, {
        e: void 0,
        t: void 0
      });
      createRenderEffect(() => _el$25.value = query());
      return _el$21;
    })();
  }
  function pageItems(pages, current) {
    if (pages <= 7) return Array.from({
      length: pages
    }, (_, index) => index);
    const items = [0];
    const start = Math.max(1, current - 1);
    const end = Math.min(pages - 2, current + 1);
    if (start > 1) items.push("ellipsis");
    for (let page = start; page <= end; page++) items.push(page);
    if (end < pages - 2) items.push("ellipsis");
    items.push(pages - 1);
    return items;
  }
  function Pagination(props) {
    const [pageSize, setPageSize] = createSignal(25);
    const [page, setPage] = createSignal(0);
    const total = () => props.rows.length;
    const pages = createMemo(() => Math.max(1, Math.ceil(total() / pageSize())));
    const safePage = () => Math.min(Math.max(0, page()), pages() - 1);
    const rangeStart = () => safePage() * pageSize();
    const rangeEnd = () => Math.min(total(), rangeStart() + pageSize());
    const items = createMemo(() => pageItems(pages(), safePage()));
    createEffect(() => {
      const start = rangeStart();
      const end = rangeEnd();
      props.rows.forEach((row, index) => {
        row.hidden = index < start || index >= end;
      });
    });
    const info = () => {
      if (total() === 0) return "No rows";
      return `Showing ${rangeStart() + 1}–${rangeEnd()} of ${total()} rows`;
    };
    return (() => {
      var _el$38 = _tmpl$20(), _el$39 = _el$38.firstChild, _el$40 = _el$39.nextSibling, _el$41 = _el$40.firstChild, _el$42 = _el$41.firstChild, _el$43 = _el$42.nextSibling, _el$44 = _el$41.nextSibling, _el$46 = _el$44.firstChild;
      insert(_el$39, info);
      _el$43.addEventListener("change", (event) => {
        setPageSize(Number(event.currentTarget.value) || 25);
        setPage(0);
      });
      insert(_el$44, createComponent(Button, {
        type: "button",
        variant: "secondary",
        size: "sm",
        "class": "r3-page-button r3-page-prev",
        title: "Previous page",
        "aria-label": "Previous page",
        get disabled() {
          return safePage() === 0;
        },
        onClick: () => setPage(Math.max(0, safePage() - 1)),
        get children() {
          return _tmpl$18();
        }
      }), _el$46);
      insert(_el$46, createComponent(For, {
        get each() {
          return items();
        },
        children: (item) => item === "ellipsis" ? _tmpl$21() : createComponent(Button, {
          type: "button",
          get variant() {
            return item === safePage() ? "primary" : "ghost";
          },
          size: "sm",
          get ["class"]() {
            return `r3-page-number${item === safePage() ? " active" : ""}`;
          },
          get ["aria-current"]() {
            return item === safePage() ? "page" : void 0;
          },
          onClick: () => setPage(item),
          children: item + 1
        })
      }));
      insert(_el$44, createComponent(Button, {
        type: "button",
        variant: "secondary",
        size: "sm",
        "class": "r3-page-button r3-page-next",
        title: "Next page",
        "aria-label": "Next page",
        get disabled() {
          return safePage() >= pages() - 1;
        },
        onClick: () => setPage(Math.min(pages() - 1, safePage() + 1)),
        get children() {
          return _tmpl$19();
        }
      }), null);
      createRenderEffect(() => _el$43.value = String(pageSize()));
      return _el$38;
    })();
  }
  function StructureTabs(props) {
    const initial = props.sections.find((section) => location.hash === `#${section.key === "foreign" ? "foreign-keys" : section.key}`)?.key || props.sections[0]?.key || "columns";
    const [active, setActive] = createSignal(initial);
    createEffect(() => {
      const activeKey = active();
      for (const section of props.sections) {
        section.panel.hidden = section.key !== activeKey;
      }
    });
    const tabs = () => props.sections.map((section) => ({
      id: section.key,
      label: section.label,
      badge: section.count
    }));
    return (() => {
      var _el$49 = _tmpl$22();
      insert(_el$49, createComponent(TabBar, {
        get tabs() {
          return tabs();
        },
        get active() {
          return active();
        },
        onSelect: (id) => setActive(id)
      }));
      return _el$49;
    })();
  }
  function Header(props) {
    return (() => {
      var _el$50 = _tmpl$23(), _el$51 = _el$50.firstChild, _el$52 = _el$51.firstChild, _el$53 = _el$52.firstChild, _el$54 = _el$53.firstChild, _el$55 = _el$54.nextSibling, _el$56 = _el$55.firstChild, _el$57 = _el$52.nextSibling;
      insert(_el$52, createComponent(Button, {
        type: "button",
        variant: "secondary",
        size: "sm",
        "class": "r3-sidebar-toggle",
        title: "Toggle sidebar",
        "aria-label": "Toggle sidebar",
        get ["aria-expanded"]() {
          return props.sidebarOpen() ? "true" : "false";
        },
        get icon() {
          return createComponent(SidebarIcon, {});
        },
        get onClick() {
          return props.onToggleSidebar;
        }
      }), _el$53);
      insert(_el$54, createComponent(Logo, {
        "class": "brand-logo"
      }));
      insert(_el$56, () => branding().title);
      insert(_el$52, createComponent(Show, {
        get when() {
          return props.model.dbSelect;
        },
        children: (select) => (() => {
          var _el$58 = _tmpl$24();
          _el$58.firstChild;
          insert(_el$58, createComponent(NativeSelectPicker, {
            get select() {
              return select();
            },
            label: "Database",
            placeholder: "Select database",
            skipEmpty: true,
            "class": "r3-db-picker-select"
          }), null);
          return _el$58;
        })()
      }), null);
      insert(_el$57, createComponent(Show, {
        get when() {
          return props.model.username;
        },
        get fallback() {
          return createComponent(Show, {
            get when() {
              return props.model.langSelect;
            },
            children: (select) => createComponent(NativeSelectPicker, {
              get select() {
                return select();
              },
              label: "Language",
              "class": "r3-lang-picker"
            })
          });
        },
        get children() {
          return createComponent(UserMenu, {
            get model() {
              return props.model;
            }
          });
        }
      }));
      return _el$50;
    })();
  }
  function AdminerApp(props) {
    const model = props.model;
    const [sidebarCollapsed, setSidebarCollapsed] = createSignal(false);
    const [sidebarOpen, setSidebarOpen] = createSignal(false);
    let breadcrumbHost;
    let contentHost;
    let hiddenFormsHost;
    try {
      setSidebarCollapsed(localStorage.getItem("r3AdminerSidebarCollapsed") === "1");
    } catch {
    }
    createEffect(() => {
      document.body.classList.add("r3-has-sidebar");
      document.body.classList.toggle("r3-sidebar-collapsed", sidebarCollapsed());
      document.body.classList.toggle("r3-sidebar-open", sidebarOpen());
    });
    onCleanup(() => {
      document.body.classList.remove("r3-has-sidebar", "r3-sidebar-collapsed", "r3-sidebar-open");
    });
    const toggleSidebar = () => {
      if (window.matchMedia("(max-width: 900px)").matches) {
        setSidebarOpen(!sidebarOpen());
        return;
      }
      const collapsed = !sidebarCollapsed();
      setSidebarCollapsed(collapsed);
      try {
        localStorage.setItem("r3AdminerSidebarCollapsed", collapsed ? "1" : "0");
      } catch {
      }
    };
    onMount(() => {
      if (model.breadcrumb && breadcrumbHost) breadcrumbHost.appendChild(model.breadcrumb);
      if (model.content && contentHost) contentHost.appendChild(model.content);
      if (hiddenFormsHost) {
        if (model.dbForm) hiddenFormsHost.appendChild(model.dbForm);
        if (model.langForm) hiddenFormsHost.appendChild(model.langForm);
        if (model.logoutForm) hiddenFormsHost.appendChild(model.logoutForm);
      }
    });
    if (model.loginPage) {
      return (() => {
        var _el$60 = _tmpl$25(), _el$61 = _el$60.firstChild, _el$62 = _el$61.firstChild, _el$63 = _el$62.firstChild, _el$64 = _el$63.nextSibling, _el$65 = _el$64.firstChild, _el$66 = _el$62.nextSibling;
        insert(_el$63, createComponent(Logo, {
          "class": "login-logo"
        }));
        insert(_el$65, () => branding().title);
        var _ref$6 = contentHost;
        typeof _ref$6 === "function" ? use(_ref$6, _el$66) : contentHost = _el$66;
        return _el$60;
      })();
    }
    return (() => {
      var _el$67 = _tmpl$26(), _el$68 = _el$67.firstChild, _el$69 = _el$68.firstChild, _el$70 = _el$69.nextSibling, _el$71 = _el$70.firstChild, _el$72 = _el$71.nextSibling, _el$73 = _el$68.nextSibling;
      insert(_el$67, createComponent(Header, {
        model,
        sidebarOpen: () => !sidebarCollapsed() || sidebarOpen(),
        onToggleSidebar: toggleSidebar
      }), _el$68);
      insert(_el$68, createComponent(Sidebar, {
        model
      }), _el$69);
      _el$69.$$click = () => setSidebarOpen(false);
      var _ref$7 = breadcrumbHost;
      typeof _ref$7 === "function" ? use(_ref$7, _el$71) : breadcrumbHost = _el$71;
      var _ref$8 = contentHost;
      typeof _ref$8 === "function" ? use(_ref$8, _el$72) : contentHost = _el$72;
      var _ref$9 = hiddenFormsHost;
      typeof _ref$9 === "function" ? use(_ref$9, _el$73) : hiddenFormsHost = _el$73;
      insert(_el$67, createComponent(Show, {
        get when() {
          return model.dataPage;
        },
        children: (dataPage) => createComponent(Show, {
          get when() {
            return dataPage().paginationHost;
          },
          get children() {
            return createComponent(Portal, {
              get mount() {
                return dataPage().paginationHost;
              },
              get children() {
                return createComponent(Pagination, {
                  get rows() {
                    return dataPage().rows;
                  }
                });
              }
            });
          }
        })
      }), null);
      insert(_el$67, createComponent(Show, {
        get when() {
          return model.structurePage;
        },
        children: (structurePage) => createComponent(Portal, {
          get mount() {
            return structurePage().tabsHost;
          },
          get children() {
            return createComponent(StructureTabs, {
              get sections() {
                return structurePage().sections;
              }
            });
          }
        })
      }), null);
      return _el$67;
    })();
  }
  delegateEvents(["click", "input"]);
  function directChildren(parent, selector) {
    return Array.from(parent.children).filter((child) => child.matches(selector));
  }
  function prepareTableList(tables) {
    const items = Array.from(tables.querySelectorAll("li"));
    let count = 0;
    for (const item of items) {
      const select = item.querySelector("a.select");
      const structure = item.querySelector("a.structure");
      if (!select && !structure) continue;
      count++;
      const active = Boolean(select?.classList.contains("active")) || Boolean(structure?.classList.contains("active"));
      if (select && structure) {
        const name = (structure.textContent || "").trim();
        const structureActive = structure.classList.contains("active");
        select.textContent = name;
        select.title = `Browse ${name}`;
        select.className = `r3-table-link${active ? " active" : ""}`;
        select.setAttribute("aria-label", `Browse table ${name}`);
        const editHref = structure.getAttribute("href") || "";
        try {
          const editUrl = new URL(editHref, location.href);
          editUrl.searchParams.delete("table");
          editUrl.searchParams.set("create", name);
          structure.setAttribute("href", editUrl.pathname + editUrl.search);
        } catch {
        }
        structure.textContent = "";
        structure.title = `Edit table ${name}`;
        structure.setAttribute("aria-label", `Edit table ${name}`);
        structure.className = "r3-table-structure r3-table-edit" + (structureActive ? " active" : "");
      } else if (select) {
        select.className = `r3-table-link${select.classList.contains("active") ? " active" : ""}`;
      } else if (structure) {
        structure.className = `r3-table-link${structure.classList.contains("active") ? " active" : ""}`;
      }
    }
    return count;
  }
  function extractActionLinks(container) {
    if (!container) return [];
    const links = Array.from(container.querySelectorAll("a"));
    return links.map((link) => {
      const href = link.getAttribute("href") || link.href;
      let kind = "other";
      let label = (link.textContent || "").trim();
      if (href.includes("create=")) {
        kind = "create";
        label = "New table";
      } else if (href.includes("sql=")) {
        kind = "query";
        label = "New query";
      } else if (href.includes("import=")) {
        kind = "import";
        label = "Import";
      } else if (href.includes("dump=") || href.includes("export=")) {
        kind = "export";
        label = "Export";
      }
      return { href, label, kind };
    });
  }
  function addActionRowButton(breadcrumb, href) {
    if (!breadcrumb) return;
    const button = document.createElement("a");
    button.className = "btn btn-primary btn-sm r3-add-row-button r3-breadcrumb-add-row";
    button.href = href;
    button.textContent = "Add row";
    button.title = "Insert a new row";
    breadcrumb.appendChild(button);
  }
  function prepareStructurePage(content) {
    let columnsPanel = null;
    const sectionPanels = [];
    for (const child of Array.from(content.children)) {
      if (!(child instanceof HTMLElement) || child.tagName !== "DIV") continue;
      if (child.classList.contains("scrollable") && !columnsPanel) {
        columnsPanel = child;
        continue;
      }
      const heading = child.querySelector(":scope > h3");
      if (!heading) continue;
      const key = heading.id === "foreign-keys" ? "foreign" : heading.id;
      if (["indexes", "foreign", "checks", "triggers"].includes(key)) {
        sectionPanels.push({ key, panel: child, heading });
      }
    }
    if (!sectionPanels.length || !columnsPanel) return null;
    columnsPanel.classList.add("r3-structure-panel", "r3-structure-section-panel");
    const structureTable = columnsPanel.querySelector("table");
    const columnCount = structureTable ? structureTable.querySelectorAll("tbody tr").length : 0;
    structureTable?.classList.add("r3-structure-grid");
    const labels = {
      indexes: "Indexes",
      foreign: "Foreign keys",
      checks: "Checks",
      triggers: "Triggers"
    };
    const empties = {
      indexes: "No secondary indexes defined.",
      foreign: "No foreign keys defined.",
      checks: "No checks defined.",
      triggers: "No triggers defined."
    };
    const sectionLabels = {
      indexes: "Manage indexes",
      foreign: "Add foreign key",
      checks: "Add check",
      triggers: "Add trigger"
    };
    const sections = [
      { key: "columns", label: "Columns", count: columnCount, panel: columnsPanel }
    ];
    for (const item of sectionPanels) {
      const count = item.panel.querySelectorAll("table tr, ul li").length;
      item.panel.classList.add("r3-structure-section-panel");
      item.heading.hidden = true;
      for (const link of Array.from(item.panel.querySelectorAll("p.links a"))) {
        link.textContent = sectionLabels[item.key] || link.textContent;
        link.classList.add("r3-panel-action");
      }
      if (!item.panel.querySelector("table, ul, ol")) {
        const empty = document.createElement("p");
        empty.className = "r3-panel-empty";
        empty.textContent = empties[item.key] || "No entries.";
        item.panel.insertBefore(empty, item.panel.firstChild);
      }
      sections.push({
        key: item.key,
        label: labels[item.key] || item.key,
        count,
        panel: item.panel
      });
    }
    const tabsHost = document.createElement("div");
    tabsHost.className = "r3-section-tabs-host";
    columnsPanel.parentNode?.insertBefore(tabsHost, columnsPanel);
    return { tabsHost, sections };
  }
  function setupDataCellNavigation(table, navigate) {
    const openCell = (cell) => {
      const href = cell.getAttribute("data-r3-edit-href");
      if (!href) return false;
      navigate(new URL(href, location.href).href, { push: true, scroll: 0 });
      return true;
    };
    table.addEventListener("click", (event) => {
      const target = event.target instanceof Element ? event.target : null;
      const cell = target?.closest("td.r3-data-cell");
      if (!cell || !target) return;
      if (target.closest("a, button, input, select, textarea, label")) return;
      if (window.getSelection && String(window.getSelection()).length) return;
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      if (openCell(cell)) event.preventDefault();
    });
    table.addEventListener("keydown", (event) => {
      if (event.key !== "Enter") return;
      const target = event.target instanceof Element ? event.target : null;
      const cell = target?.closest("td.r3-data-cell");
      if (!cell) return;
      if (openCell(cell)) event.preventDefault();
    });
  }
  function prepareDataPage(filterForm, resultForm, queryLine, navigate) {
    const workspace = document.createElement("div");
    workspace.className = "r3-data-workspace";
    resultForm.parentNode?.insertBefore(workspace, resultForm);
    filterForm.remove();
    queryLine?.remove();
    resultForm.classList.add("r3-result-form");
    workspace.appendChild(resultForm);
    for (const paragraph of Array.from(resultForm.querySelectorAll("p"))) {
      if (paragraph.querySelector('a[href="#import"]')) paragraph.remove();
    }
    let footer = resultForm.querySelector(".footer");
    if (footer) {
      let kept = 0;
      for (const fieldset of Array.from(footer.querySelectorAll("fieldset"))) {
        if (fieldset.querySelector(
          'input[name="edit"], input[name="clone"], input[name="delete"]'
        )) {
          kept++;
        } else {
          fieldset.remove();
        }
      }
      if (kept) {
        footer.classList.add("r3-result-footer");
      } else {
        footer.remove();
        footer = null;
      }
    }
    const table = resultForm.querySelector("#table");
    if (!table || !table.querySelector('tbody td[id^="val["]')) {
      const message = resultForm.querySelector(".message");
      if (message) {
        message.classList.add("r3-data-empty");
        if (/^No rows\.?$/i.test((message.textContent || "").trim())) {
          message.textContent = "No rows in this table.";
        }
      }
      return null;
    }
    table.classList.add("r3-data-grid");
    const wrap = table.closest(".scrollable");
    wrap?.classList.add("r3-data-grid-wrap");
    const rows = Array.from(table.querySelectorAll("tbody tr"));
    rows.forEach((row, rowIndex) => {
      const firstCell = row.querySelector("td:first-child");
      if (firstCell) firstCell.dataset.r3Row = String(rowIndex + 1);
      const edit = row.querySelector("a.edit");
      const href = edit?.getAttribute("href") || "";
      for (const cell of Array.from(row.children)) {
        if (!(cell instanceof HTMLTableCellElement)) continue;
        if (!cell.id.startsWith("val[")) continue;
        cell.classList.add("r3-data-cell");
        cell.title = "Click to edit row";
        if (href) {
          cell.setAttribute("data-r3-edit-href", href);
          cell.tabIndex = 0;
        }
      }
    });
    setupDataCellNavigation(table, navigate);
    const paginationHost = document.createElement("div");
    paginationHost.className = "r3-pagination-host";
    if (footer && footer.parentNode === resultForm) {
      resultForm.insertBefore(paginationHost, footer);
    } else {
      resultForm.appendChild(paginationHost);
    }
    return { resultForm, rows, paginationHost };
  }
  function prepareTablePage(content, breadcrumb, navigate) {
    const actionBar = directChildren(content, "p.links")[0] || null;
    if (!actionBar) return null;
    const links = Array.from(actionBar.querySelectorAll(":scope > a"));
    if (!links.length) return null;
    let selectLink = null;
    let structureLink = null;
    let addRowLink = null;
    for (const link of links) {
      const href = link.getAttribute("href") || "";
      if (!selectLink && /[?&]select=/.test(href)) selectLink = link;
      else if (!structureLink && /[?&]table=/.test(href)) structureLink = link;
      else if (!addRowLink && /[?&]edit=/.test(href)) addRowLink = link;
    }
    if (!selectLink && !structureLink) return null;
    const addRowHref = addRowLink?.getAttribute("href") || "";
    if (addRowHref) addActionRowButton(breadcrumb, addRowHref);
    const heading = directChildren(content, "h2")[0] || null;
    heading?.remove();
    actionBar.remove();
    const structurePage = prepareStructurePage(content);
    if (structurePage) {
      return { kind: "structure", dataPage: null, structurePage };
    }
    let filterForm = null;
    let resultForm = null;
    let queryLine = null;
    for (const child of Array.from(content.children)) {
      if (!(child instanceof HTMLElement)) continue;
      if (child.tagName === "FORM" && child.id === "form") {
        filterForm = child;
      } else if (child.tagName === "P" && child.querySelector(":scope > code.sql")) {
        queryLine = child;
      } else if (child.tagName === "FORM" && (child.getAttribute("method") || "").toLowerCase() === "post" && (child.querySelector("#table") || child.querySelector(".footer") || child.querySelector(".message"))) {
        resultForm = child;
      }
    }
    if (filterForm && resultForm) {
      const dataPage = prepareDataPage(filterForm, resultForm, queryLine, navigate);
      return { kind: "data", dataPage, structurePage: null };
    }
    return { kind: "generic", dataPage: null, structurePage: null };
  }
  function prepareCreateTable(content) {
    const params = new URLSearchParams(location.search);
    if (params.get("create") !== "" || params.has("table")) return;
    const form = content.querySelector("form#form") || document.getElementById("form");
    if (!(form instanceof HTMLFormElement) || form.dataset.r3CreateReady === "1") return;
    if (!form.querySelector('input[name^="fields["][name$="][field]"]')) return;
    form.dataset.r3CreateReady = "1";
    const engine = form.querySelector('select[name="Engine"]');
    if (engine) {
      for (const option of Array.from(engine.options)) {
        if (option.value === "InnoDB") {
          option.textContent = "InnoDB (MySQL default)";
          if (!engine.value) engine.value = "InnoDB";
          break;
        }
      }
    }
    const hint = document.createElement("p");
    hint.className = "r3-create-hint";
    hint.textContent = "InnoDB is selected by default (MySQL-compatible storage engine). Add at least one column before saving.";
    form.insertBefore(hint, form.firstChild);
    const error = document.createElement("p");
    error.id = "r3-create-column-error";
    error.className = "r3-create-error";
    error.setAttribute("role", "alert");
    error.hidden = true;
    form.insertBefore(error, hint.nextSibling);
    form.addEventListener(
      "submit",
      (event) => {
        if (engine && !engine.value) engine.value = "InnoDB";
        const inputs = Array.from(
          form.querySelectorAll('input[name^="fields["][name$="][field]"]')
        );
        const hasColumn = inputs.some((input) => input.value.trim() !== "");
        if (!hasColumn) {
          event.preventDefault();
          event.stopImmediatePropagation();
          error.textContent = "Add at least one column name before saving the table.";
          error.hidden = false;
          inputs[0]?.focus();
        }
      },
      true
    );
  }
  function prepareModel(navigate) {
    const content = document.getElementById("content");
    const foot = document.getElementById("foot");
    const menu = document.getElementById("menu");
    if (!(content instanceof HTMLElement) || !foot || !menu) return null;
    const forms = Array.from(foot.querySelectorAll("form"));
    const dbForm = forms.find((form) => form.querySelector('select[name="db"]')) || null;
    const langForm = forms.find((form) => form.querySelector('select[name="lang"]')) || null;
    const logoutForm = foot.querySelector(".logout")?.closest("form") || forms.find((form) => form.querySelector("#logout")) || null;
    const username = (foot.querySelector(".logout span")?.textContent || "").trim() || "";
    const donationHref = foot.querySelector("#donation")?.getAttribute("href") || "";
    const tables = foot.querySelector("#tables");
    const actionsEl = menu.querySelector("p.links");
    const actions = extractActionLinks(actionsEl);
    const logins = document.getElementById("logins");
    const hasNavigation = Boolean(
      dbForm || tables || actions.length || logoutForm || logins?.querySelector("a")
    );
    const loginPage = !hasNavigation;
    const breadcrumb = content.querySelector("#breadcrumb");
    const tablePage = loginPage ? null : prepareTablePage(content, breadcrumb, navigate);
    if (!tablePage || tablePage.kind === "generic") prepareCreateTable(content);
    const tableCount = tables ? prepareTableList(tables) : 0;
    foot.remove();
    return {
      loginPage,
      username,
      donationHref,
      dbSelect: dbForm?.querySelector('select[name="db"]') || null,
      dbForm,
      langSelect: langForm?.querySelector('select[name="lang"]') || null,
      langForm,
      logoutForm,
      tables,
      tableCount,
      logins: logins && logins.querySelector("a") ? logins : null,
      actions,
      breadcrumb,
      content,
      dataPage: tablePage?.dataPage || null,
      structurePage: tablePage?.structurePage || null
    };
  }
  const prefetchCache = /* @__PURE__ */ new Map();
  const loadedExternalScripts = /* @__PURE__ */ new Set();
  let baseGlobalsReady = false;
  let pageNonce = "";
  function markBaseGlobalsReady() {
    baseGlobalsReady = true;
  }
  function capturePageNonce() {
    const current = document.currentScript;
    if (current instanceof HTMLScriptElement && current.nonce) {
      pageNonce = current.nonce;
      return;
    }
    const source = document.querySelector("script[nonce]");
    pageNonce = source ? source.nonce || source.getAttribute("nonce") || "" : "";
  }
  function isAdminerUrl(url) {
    const base = location.pathname.substring(0, location.pathname.lastIndexOf("/") + 1);
    return url.origin === location.origin && url.pathname.startsWith(base);
  }
  function eligibleLink(link) {
    if (!link || link.tagName !== "A") return null;
    const anchor = link;
    if (anchor.target && anchor.target !== "_self") return null;
    if (anchor.hasAttribute("download") || anchor.hasAttribute("onclick") || anchor.hasAttribute("data-onclick")) {
      return null;
    }
    const href = anchor.getAttribute("href");
    if (!href || href.startsWith("#") || /^(javascript|mailto|tel):/i.test(href)) return null;
    let url;
    try {
      url = new URL(anchor.href, location.href);
    } catch {
      return null;
    }
    if (!isAdminerUrl(url)) return null;
    if (url.pathname === location.pathname && url.search === location.search && url.hash) {
      return null;
    }
    return url;
  }
  function fetchPage(url) {
    const now = Date.now();
    const cached = prefetchCache.get(url);
    if (cached && now - cached.time < 1e4) return cached.promise;
    for (const [key, entry] of prefetchCache) {
      if (now - entry.time > 1e4) prefetchCache.delete(key);
    }
    const promise = fetch(url, {
      credentials: "same-origin",
      headers: { "X-Requested-With": "r3panel-adminer" }
    }).then(async (response) => {
      const type = response.headers.get("content-type") || "";
      if (!response.ok || !type.includes("text/html")) {
        return { ok: false, url: response.url || url, html: "" };
      }
      return { ok: true, url: response.url || url, html: await response.text() };
    }).catch((error) => {
      prefetchCache.delete(url);
      throw error;
    });
    prefetchCache.set(url, { time: now, promise });
    return promise;
  }
  function buildExternalScript(old) {
    const external = document.createElement("script");
    for (const attr of Array.from(old.attributes)) {
      if (attr.name.toLowerCase() === "nonce") continue;
      try {
        external.setAttribute(attr.name, attr.value);
      } catch {
      }
    }
    external.src = old.src;
    external.async = false;
    external.nonce = pageNonce;
    return external;
  }
  function rewriteInlineScript(source) {
    if (source.includes("const offlineMessage") && baseGlobalsReady) return "";
    if (source.includes("indexColumns") && /^const indexColumns\s*=/m.test(source)) {
      const parsed = source.match(
        /^const indexColumns\s*=\s*([\s\S]*);\s*selectFieldChange\.call\(([\s\S]*)\);\s*$/m
      );
      if (parsed) {
        return "(function(){var v=" + parsed[1] + ';try{if(typeof indexColumns!=="undefined"&&indexColumns&&typeof indexColumns==="object"){for(var k in indexColumns)delete indexColumns[k];for(var n in v)indexColumns[n]=v[n];}else{window.indexColumns=v;}}catch(e){window.indexColumns=v;}selectFieldChange.call(' + parsed[2] + ");})();";
      }
      return "(function(){\n" + source + "\n})();";
    }
    if (/^(?:const|let)\s+/m.test(source)) {
      return "(function(){\n" + source.replace(/^((?:const|let)\s+)(?=[A-Za-z_$])/gm, "var ") + "\n})();";
    }
    return source;
  }
  function executeBodyScripts() {
    const scripts = Array.from(document.body.querySelectorAll("script"));
    for (const old of scripts) {
      if (!old.parentNode) continue;
      if (old.src) {
        if (loadedExternalScripts.has(old.src)) {
          old.parentNode.removeChild(old);
          continue;
        }
        loadedExternalScripts.add(old.src);
        old.parentNode.replaceChild(buildExternalScript(old), old);
        continue;
      }
      const inline = document.createElement("script");
      for (const attr of Array.from(old.attributes)) {
        if (attr.name.toLowerCase() === "nonce") continue;
        try {
          inline.setAttribute(attr.name, attr.value);
        } catch {
        }
      }
      inline.nonce = pageNonce;
      const source = old.textContent || "";
      if (source.includes("const offlineMessage") && baseGlobalsReady) {
        old.parentNode.removeChild(old);
        continue;
      }
      const rewritten = rewriteInlineScript(source);
      if (!rewritten) {
        old.parentNode.removeChild(old);
        continue;
      }
      inline.textContent = rewritten;
      old.parentNode.replaceChild(inline, old);
    }
  }
  function replaceBody(doc) {
    const cleanClass = (doc.body.className || "").split(/\s+/).filter((name) => name && !name.startsWith("r3-")).join(" ");
    document.body.className = cleanClass;
    while (document.body.firstChild) document.body.removeChild(document.body.firstChild);
    const fragment = document.createDocumentFragment();
    for (const child of Array.from(doc.body.childNodes)) {
      fragment.appendChild(document.importNode(child, true));
    }
    document.body.appendChild(fragment);
  }
  let disposeRoot = null;
  let mountNode = null;
  let navSeq = 0;
  function unmountShell() {
    if (disposeRoot) {
      disposeRoot();
      disposeRoot = null;
    }
    if (mountNode) {
      mountNode.remove();
      mountNode = null;
    }
  }
  function mountShell() {
    const model = prepareModel(softNavigate);
    if (!model) return;
    mountNode = document.createElement("div");
    mountNode.id = "r3-adminer-root";
    document.body.appendChild(mountNode);
    disposeRoot = render(() => createComponent(AdminerApp, {
      model
    }), mountNode);
  }
  function finishNavigation(seq) {
    if (seq === navSeq) document.documentElement.classList.remove("r3-navigating");
  }
  function softNavigate(url, opts = {}) {
    const seq = ++navSeq;
    document.documentElement.classList.add("r3-navigating");
    fetchPage(url).then((page) => {
      if (seq !== navSeq) return;
      if (!page.ok || !page.html) {
        location.href = url;
        return;
      }
      let finalUrl;
      try {
        finalUrl = new URL(page.url);
      } catch {
        location.href = url;
        return;
      }
      if (!isAdminerUrl(finalUrl)) {
        location.href = url;
        return;
      }
      const doc = new DOMParser().parseFromString(page.html, "text/html");
      if (!doc.getElementById("content") || !doc.getElementById("foot")) {
        location.href = finalUrl.href;
        return;
      }
      if (opts.push) {
        try {
          const currentState = Object.assign({}, history.state || {}, {
            r3Scroll: window.scrollY
          });
          history.replaceState(currentState, "", location.href);
          history.pushState({
            r3Scroll: opts.scroll || 0
          }, "", finalUrl.href);
        } catch {
        }
      }
      unmountShell();
      replaceBody(doc);
      document.title = doc.title;
      executeBodyScripts();
      mountShell();
      window.scrollTo(0, typeof opts.scroll === "number" ? opts.scroll : 0);
    }).catch(() => {
      if (seq === navSeq) location.href = url;
    }).finally(() => finishNavigation(seq));
  }
  function installNavigation() {
    document.addEventListener("click", (event) => {
      if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
        return;
      }
      const target = event.target instanceof Element ? event.target : null;
      const link = target ? target.closest("a[href]") : null;
      const url = eligibleLink(link);
      if (!url) return;
      if (url.href === location.href) {
        event.preventDefault();
        return;
      }
      event.preventDefault();
      softNavigate(url.href, {
        push: true,
        scroll: 0
      });
    });
    const prefetch = (event) => {
      const target = event.target instanceof Element ? event.target : null;
      const link = target ? target.closest("a[href]") : null;
      const url = eligibleLink(link);
      if (!url) return;
      fetchPage(url.href).catch(() => void 0);
    };
    document.addEventListener("pointerdown", prefetch);
    document.addEventListener("focusin", prefetch);
    window.addEventListener("popstate", (event) => {
      let url;
      try {
        url = new URL(location.href);
      } catch {
        return;
      }
      if (!isAdminerUrl(url)) {
        location.reload();
        return;
      }
      const state = event.state;
      const scroll = state && typeof state.r3Scroll === "number" ? state.r3Scroll : 0;
      softNavigate(location.href, {
        push: false,
        scroll
      });
    });
  }
  function boot() {
    markBaseGlobalsReady();
    mountShell();
  }
  capturePageNonce();
  installNavigation();
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", boot, {
      once: true
    });
  } else {
    boot();
  }
})();
