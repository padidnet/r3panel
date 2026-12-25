(function() {
  "use strict";
  const IS_DEV = false;
  const equalFn = (a, b) => a === b;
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
      const t = document.createElement("template");
      t.innerHTML = html;
      return t.content.firstChild;
    };
    const fn = () => (node || (node = create())).cloneNode(true);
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
  function className(node, value) {
    if (value == null) node.removeAttribute("class");
    else node.className = value;
  }
  function addEventListener(node, name, handler, delegate) {
    {
      if (Array.isArray(handler)) {
        node[`$$${name}`] = handler[0];
        node[`$$${name}Data`] = handler[1];
      } else node[`$$${name}`] = handler;
    }
  }
  function use(fn, element, arg) {
    return untrack(() => fn(element, arg));
  }
  function insert(parent, accessor, marker, initial) {
    if (marker !== void 0 && !initial) initial = [];
    if (typeof accessor !== "function") return insertExpression(parent, accessor, initial, marker);
    createRenderEffect((current) => insertExpression(parent, accessor(), current, marker), initial);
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
  var _tmpl$ = /* @__PURE__ */ template(`<svg viewBox="0 0 16 16"fill=none aria-hidden=true><rect x=2 y=2.5 width=12 height=11 rx=2 stroke=currentColor stroke-width=1.6></rect><path d="M6 2.5v11"stroke=currentColor stroke-width=1.6>`), _tmpl$2 = /* @__PURE__ */ template(`<svg viewBox="0 0 502.4 502.4"aria-hidden=true><polygon fill=var(--logo-light) points="125.6,467.2 0,251.2 125.6,35.2 376.8,35.2 502.4,251.2 376.8,467.2"></polygon><polygon fill=var(--logo-dark) points="125.6,467.2 0,251.2 219.2,180.8 376.8,35.2 502.4,251.2 350.4,427.2">`), _tmpl$3 = /* @__PURE__ */ template(`<svg viewBox="0 0 16 16"fill=none aria-hidden=true><path d="m4 6 4 4 4-4"stroke=currentColor stroke-width=1.7 stroke-linecap=round stroke-linejoin=round>`), _tmpl$4 = /* @__PURE__ */ template(`<svg viewBox="0 0 16 16"fill=none aria-hidden=true><circle cx=7 cy=7 r=4.2 stroke=currentColor stroke-width=1.6></circle><path d="m10.2 10.2 3.3 3.3"stroke=currentColor stroke-width=1.6 stroke-linecap=round>`), _tmpl$5 = /* @__PURE__ */ template(`<svg viewBox="0 0 16 16"fill=none aria-hidden=true><path d="M13 8a5 5 0 1 1-1.4-3.5M13 2.5V5h-2.5"stroke=currentColor stroke-width=1.6 stroke-linecap=round stroke-linejoin=round>`), _tmpl$6 = /* @__PURE__ */ template(`<div class=r3-dropdown-menu role=listbox>`), _tmpl$7 = /* @__PURE__ */ template(`<div><button type=button class=r3-dropdown-button aria-haspopup=listbox><span class=r3-dropdown-value></span><span class=r3-dropdown-chevron>`), _tmpl$8 = /* @__PURE__ */ template(`<div class=r3-dropdown-group>`), _tmpl$9 = /* @__PURE__ */ template(`<button type=button role=option>`), _tmpl$0 = /* @__PURE__ */ template(`<a class=r3-user-donate target=_blank rel="noreferrer noopener">♥ Donate to Adminer`), _tmpl$1 = /* @__PURE__ */ template(`<div class=r3-user-dropdown role=menu>`), _tmpl$10 = /* @__PURE__ */ template(`<div class=r3-user-menu><button type=button class=r3-user-trigger aria-haspopup=menu><span class=r3-user-avatar aria-hidden=true></span><span class=r3-user-name></span><span class=r3-user-chevron>`), _tmpl$11 = /* @__PURE__ */ template(`<div class=r3-dropdown-row><span class=r3-dropdown-label>Language`), _tmpl$12 = /* @__PURE__ */ template(`<a>`), _tmpl$13 = /* @__PURE__ */ template(`<div class=r3-new-menu-list role=menu>`), _tmpl$14 = /* @__PURE__ */ template(`<div class=r3-new-menu><button type=button class=r3-new-button aria-haspopup=menu aria-label="More actions"title=Actions><span class=r3-new-ellipsis aria-hidden=true>…`), _tmpl$15 = /* @__PURE__ */ template(`<div class=r3-sidebar-empty>`), _tmpl$16 = /* @__PURE__ */ template(`<div class="r3-sidebar-section r3-sidebar-logins"><button type=button class=r3-sidebar-section-toggle><span>Logins</span></button><div class=r3-sidebar-section-body>`), _tmpl$17 = /* @__PURE__ */ template(`<aside id=r3-sidebar class=r3-sidebar aria-label="Database navigation"><div class=r3-sidebar-tools><div class=r3-sidebar-search><span class=r3-sidebar-search-icon aria-hidden=true></span><input type=search placeholder="Search tables"aria-label="Search tables"><button type=button class="r3-icon-button r3-sidebar-refresh"title=Refresh aria-label=Refresh></button></div></div><div class=r3-sidebar-section><button type=button class=r3-sidebar-section-toggle><span>Tables</span><span class=r3-count></span></button><div class=r3-sidebar-section-body><div>`), _tmpl$18 = /* @__PURE__ */ template(`<div class=r3-data-pagination><span class=r3-pagination-info></span><div class=r3-pagination-controls><label class=r3-page-size>Rows per page<select aria-label="Rows per page"><option value=25>25</option><option value=50>50</option><option value=100>100</option></select></label><span class=r3-page-nav><button type=button class="r3-page-button r3-page-prev"title="Previous page"aria-label="Previous page"><span aria-hidden=true>‹</span></button><span class=r3-page-numbers></span><button type=button class="r3-page-button r3-page-next"title="Next page"aria-label="Next page"><span aria-hidden=true>›`), _tmpl$19 = /* @__PURE__ */ template(`<span class=r3-page-ellipsis>…`), _tmpl$20 = /* @__PURE__ */ template(`<button type=button>`), _tmpl$21 = /* @__PURE__ */ template(`<div class=r3-section-tabs role=tablist aria-label="Table structure sections">`), _tmpl$22 = /* @__PURE__ */ template(`<button type=button role=tab><span class=r3-count>`), _tmpl$23 = /* @__PURE__ */ template(`<header class=r3-adminer-header><div class=r3-header-inner><div class=r3-header-left><button type=button class=r3-sidebar-toggle title="Toggle sidebar"aria-label="Toggle sidebar"></button><span class=r3-brand aria-label="r3panel Adminer"></span></div><div class=r3-header-right>`), _tmpl$24 = /* @__PURE__ */ template(`<div class=r3-db-picker><span class=r3-db-label>Database:`), _tmpl$25 = /* @__PURE__ */ template(`<div class=r3-login-shell><div class=r3-login-panel><div class=r3-login-brand aria-label=r3panel><span class=r3-brand></span></div><div class=r3-login-content>`), _tmpl$26 = /* @__PURE__ */ template(`<div class=r3-adminer><div class=r3-adminer-body><div class=r3-sidebar-backdrop></div><main class=r3-adminer-main><div class=r3-pagebar></div><div class=r3-content-slot></div></main></div><div class=r3-native-forms hidden>`);
  function SidebarIcon() {
    return _tmpl$();
  }
  function BrandMark() {
    return _tmpl$2();
  }
  function ChevronIcon() {
    return _tmpl$3();
  }
  function SearchIcon() {
    return _tmpl$4();
  }
  function RefreshIcon() {
    return _tmpl$5();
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
      var _el$6 = _tmpl$7(), _el$7 = _el$6.firstChild, _el$8 = _el$7.firstChild, _el$9 = _el$8.nextSibling;
      var _ref$ = wrap;
      typeof _ref$ === "function" ? use(_ref$, _el$6) : wrap = _el$6;
      _el$7.$$click = (event) => {
        event.stopPropagation();
        setOpen(!open());
      };
      insert(_el$8, currentLabel);
      insert(_el$9, createComponent(ChevronIcon, {}));
      insert(_el$6, createComponent(Show, {
        get when() {
          return open();
        },
        get children() {
          var _el$0 = _tmpl$6();
          _el$0.$$click = (event) => event.stopPropagation();
          insert(_el$0, createComponent(For, {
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
                  var _el$1 = _tmpl$8();
                  insert(_el$1, () => option.group);
                  return _el$1;
                }
              }), (() => {
                var _el$10 = _tmpl$9();
                _el$10.$$click = () => {
                  setOpen(false);
                  if (option.value !== props.value) props.onChange(option.value);
                };
                insert(_el$10, () => option.label);
                createRenderEffect((_p$) => {
                  var _v$4 = `r3-dropdown-option${option.value === props.value ? " selected" : ""}`, _v$5 = option.value === props.value ? "true" : "false";
                  _v$4 !== _p$.e && className(_el$10, _p$.e = _v$4);
                  _v$5 !== _p$.t && setAttribute(_el$10, "aria-selected", _p$.t = _v$5);
                  return _p$;
                }, {
                  e: void 0,
                  t: void 0
                });
                return _el$10;
              })()];
            }
          }));
          return _el$0;
        }
      }), null);
      createRenderEffect((_p$) => {
        var _v$ = `r3-dropdown${props.class ? ` ${props.class}` : ""}${open() ? " open" : ""}`, _v$2 = open() ? "true" : "false", _v$3 = props.ariaLabel;
        _v$ !== _p$.e && className(_el$6, _p$.e = _v$);
        _v$2 !== _p$.t && setAttribute(_el$7, "aria-expanded", _p$.t = _v$2);
        _v$3 !== _p$.a && setAttribute(_el$7, "aria-label", _p$.a = _v$3);
        return _p$;
      }, {
        e: void 0,
        t: void 0,
        a: void 0
      });
      return _el$6;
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
      var _el$11 = _tmpl$10(), _el$12 = _el$11.firstChild, _el$13 = _el$12.firstChild, _el$14 = _el$13.nextSibling, _el$15 = _el$14.nextSibling;
      var _ref$2 = wrap;
      typeof _ref$2 === "function" ? use(_ref$2, _el$11) : wrap = _el$11;
      _el$12.$$click = (event) => {
        event.stopPropagation();
        setOpen(!open());
      };
      insert(_el$13, () => username().charAt(0).toUpperCase());
      insert(_el$14, username);
      insert(_el$15, createComponent(ChevronIcon, {}));
      insert(_el$11, createComponent(Show, {
        get when() {
          return open();
        },
        get children() {
          var _el$16 = _tmpl$1();
          _el$16.$$click = (event) => event.stopPropagation();
          insert(_el$16, createComponent(Show, {
            get when() {
              return props.model.langSelect;
            },
            children: (select) => (() => {
              var _el$18 = _tmpl$11();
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
          }), null);
          insert(_el$16, createComponent(Show, {
            get when() {
              return props.model.donationHref;
            },
            get children() {
              var _el$17 = _tmpl$0();
              createRenderEffect(() => setAttribute(_el$17, "href", props.model.donationHref));
              return _el$17;
            }
          }), null);
          return _el$16;
        }
      }), null);
      createRenderEffect(() => setAttribute(_el$12, "aria-expanded", open() ? "true" : "false"));
      return _el$11;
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
      var _el$20 = _tmpl$12();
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
      var _el$21 = _tmpl$17(), _el$22 = _el$21.firstChild, _el$23 = _el$22.firstChild, _el$24 = _el$23.firstChild, _el$25 = _el$24.nextSibling, _el$26 = _el$25.nextSibling, _el$30 = _el$22.nextSibling, _el$31 = _el$30.firstChild, _el$32 = _el$31.firstChild, _el$33 = _el$32.nextSibling, _el$34 = _el$31.nextSibling, _el$35 = _el$34.firstChild;
      insert(_el$24, createComponent(SearchIcon, {}));
      _el$25.$$input = (event) => filterTables(event.currentTarget.value);
      _el$26.$$click = () => location.reload();
      insert(_el$26, createComponent(RefreshIcon, {}));
      insert(_el$23, createComponent(Show, {
        get when() {
          return props.model.actions.length > 0;
        },
        get children() {
          var _el$27 = _tmpl$14(), _el$28 = _el$27.firstChild;
          var _ref$3 = actionsWrap;
          typeof _ref$3 === "function" ? use(_ref$3, _el$27) : actionsWrap = _el$27;
          _el$28.$$click = (event) => {
            event.stopPropagation();
            setActionsOpen(!actionsOpen());
          };
          insert(_el$27, createComponent(Show, {
            get when() {
              return actionsOpen();
            },
            get children() {
              var _el$29 = _tmpl$13();
              insert(_el$29, createComponent(For, {
                get each() {
                  return props.model.actions;
                },
                children: (action) => renderAction(action)
              }));
              return _el$29;
            }
          }), null);
          createRenderEffect(() => setAttribute(_el$28, "aria-expanded", actionsOpen() ? "true" : "false"));
          return _el$27;
        }
      }), null);
      _el$31.$$click = () => setTablesCollapsed(!tablesCollapsed());
      insert(_el$33, () => props.model.tableCount);
      var _ref$4 = tablesHost;
      typeof _ref$4 === "function" ? use(_ref$4, _el$35) : tablesHost = _el$35;
      insert(_el$34, createComponent(Show, {
        get when() {
          return emptyText();
        },
        get children() {
          var _el$36 = _tmpl$15();
          insert(_el$36, emptyText);
          return _el$36;
        }
      }), null);
      insert(_el$21, createComponent(Show, {
        get when() {
          return props.model.logins;
        },
        get children() {
          var _el$37 = _tmpl$16(), _el$38 = _el$37.firstChild, _el$39 = _el$38.nextSibling;
          _el$38.$$click = () => setLoginsCollapsed(!loginsCollapsed());
          var _ref$5 = loginsHost;
          typeof _ref$5 === "function" ? use(_ref$5, _el$39) : loginsHost = _el$39;
          createRenderEffect((_p$) => {
            var _v$8 = loginsCollapsed() ? "false" : "true", _v$9 = loginsCollapsed();
            _v$8 !== _p$.e && setAttribute(_el$38, "aria-expanded", _p$.e = _v$8);
            _v$9 !== _p$.t && (_el$39.hidden = _p$.t = _v$9);
            return _p$;
          }, {
            e: void 0,
            t: void 0
          });
          return _el$37;
        }
      }), null);
      createRenderEffect((_p$) => {
        var _v$0 = tablesCollapsed() ? "false" : "true", _v$1 = tablesCollapsed();
        _v$0 !== _p$.e && setAttribute(_el$31, "aria-expanded", _p$.e = _v$0);
        _v$1 !== _p$.t && (_el$34.hidden = _p$.t = _v$1);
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
      var _el$40 = _tmpl$18(), _el$41 = _el$40.firstChild, _el$42 = _el$41.nextSibling, _el$43 = _el$42.firstChild, _el$44 = _el$43.firstChild, _el$45 = _el$44.nextSibling, _el$46 = _el$43.nextSibling, _el$47 = _el$46.firstChild, _el$48 = _el$47.nextSibling, _el$49 = _el$48.nextSibling;
      insert(_el$41, info);
      _el$45.addEventListener("change", (event) => {
        setPageSize(Number(event.currentTarget.value) || 25);
        setPage(0);
      });
      _el$47.$$click = () => setPage(Math.max(0, safePage() - 1));
      insert(_el$48, createComponent(For, {
        get each() {
          return items();
        },
        children: (item) => item === "ellipsis" ? _tmpl$19() : (() => {
          var _el$51 = _tmpl$20();
          _el$51.$$click = () => setPage(item);
          insert(_el$51, item + 1);
          createRenderEffect((_p$) => {
            var _v$12 = `r3-page-number${item === safePage() ? " active" : ""}`, _v$13 = item === safePage() ? "page" : void 0;
            _v$12 !== _p$.e && className(_el$51, _p$.e = _v$12);
            _v$13 !== _p$.t && setAttribute(_el$51, "aria-current", _p$.t = _v$13);
            return _p$;
          }, {
            e: void 0,
            t: void 0
          });
          return _el$51;
        })()
      }));
      _el$49.$$click = () => setPage(Math.min(pages() - 1, safePage() + 1));
      createRenderEffect((_p$) => {
        var _v$10 = safePage() === 0, _v$11 = safePage() >= pages() - 1;
        _v$10 !== _p$.e && (_el$47.disabled = _p$.e = _v$10);
        _v$11 !== _p$.t && (_el$49.disabled = _p$.t = _v$11);
        return _p$;
      }, {
        e: void 0,
        t: void 0
      });
      createRenderEffect(() => _el$45.value = String(pageSize()));
      return _el$40;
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
    return (() => {
      var _el$52 = _tmpl$21();
      insert(_el$52, createComponent(For, {
        get each() {
          return props.sections;
        },
        children: (section) => (() => {
          var _el$53 = _tmpl$22(), _el$54 = _el$53.firstChild;
          _el$53.$$click = () => setActive(section.key);
          insert(_el$53, () => section.label, _el$54);
          insert(_el$54, () => section.count);
          createRenderEffect((_p$) => {
            var _v$14 = active() === section.key ? "true" : "false", _v$15 = `r3-section-tab${active() === section.key ? " active" : ""}`, _v$16 = section.key;
            _v$14 !== _p$.e && setAttribute(_el$53, "aria-selected", _p$.e = _v$14);
            _v$15 !== _p$.t && className(_el$53, _p$.t = _v$15);
            _v$16 !== _p$.a && setAttribute(_el$53, "data-r3-section", _p$.a = _v$16);
            return _p$;
          }, {
            e: void 0,
            t: void 0,
            a: void 0
          });
          return _el$53;
        })()
      }));
      return _el$52;
    })();
  }
  function Header(props) {
    return (() => {
      var _el$55 = _tmpl$23(), _el$56 = _el$55.firstChild, _el$57 = _el$56.firstChild, _el$58 = _el$57.firstChild, _el$59 = _el$58.nextSibling, _el$60 = _el$57.nextSibling;
      addEventListener(_el$58, "click", props.onToggleSidebar);
      insert(_el$58, createComponent(SidebarIcon, {}));
      insert(_el$59, createComponent(BrandMark, {}));
      insert(_el$57, createComponent(Show, {
        get when() {
          return props.model.dbSelect;
        },
        children: (select) => (() => {
          var _el$61 = _tmpl$24();
          _el$61.firstChild;
          insert(_el$61, createComponent(NativeSelectPicker, {
            get select() {
              return select();
            },
            label: "Database",
            placeholder: "Select database",
            skipEmpty: true,
            "class": "r3-db-picker-select"
          }), null);
          return _el$61;
        })()
      }), null);
      insert(_el$60, createComponent(Show, {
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
      createRenderEffect(() => setAttribute(_el$58, "aria-expanded", props.sidebarOpen() ? "true" : "false"));
      return _el$55;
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
        var _el$63 = _tmpl$25(), _el$64 = _el$63.firstChild, _el$65 = _el$64.firstChild, _el$66 = _el$65.firstChild, _el$67 = _el$65.nextSibling;
        insert(_el$66, createComponent(BrandMark, {}));
        var _ref$6 = contentHost;
        typeof _ref$6 === "function" ? use(_ref$6, _el$67) : contentHost = _el$67;
        return _el$63;
      })();
    }
    return (() => {
      var _el$68 = _tmpl$26(), _el$69 = _el$68.firstChild, _el$70 = _el$69.firstChild, _el$71 = _el$70.nextSibling, _el$72 = _el$71.firstChild, _el$73 = _el$72.nextSibling, _el$74 = _el$69.nextSibling;
      insert(_el$68, createComponent(Header, {
        model,
        sidebarOpen: () => !sidebarCollapsed() || sidebarOpen(),
        onToggleSidebar: toggleSidebar
      }), _el$69);
      insert(_el$69, createComponent(Sidebar, {
        model
      }), _el$70);
      _el$70.$$click = () => setSidebarOpen(false);
      var _ref$7 = breadcrumbHost;
      typeof _ref$7 === "function" ? use(_ref$7, _el$72) : breadcrumbHost = _el$72;
      var _ref$8 = contentHost;
      typeof _ref$8 === "function" ? use(_ref$8, _el$73) : contentHost = _el$73;
      var _ref$9 = hiddenFormsHost;
      typeof _ref$9 === "function" ? use(_ref$9, _el$74) : hiddenFormsHost = _el$74;
      insert(_el$68, createComponent(Show, {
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
      insert(_el$68, createComponent(Show, {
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
      return _el$68;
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
    button.className = "r3-add-row-button r3-breadcrumb-add-row";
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
