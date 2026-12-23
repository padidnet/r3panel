import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const openapi = JSON.parse(readFileSync(join(root, "openapi.json"), "utf8"));
const actions = JSON.parse(readFileSync(join(root, "src/actions.json"), "utf8"));

function resolveSchema(schema) {
  if (!schema) return {};
  if (schema.$ref) {
    const name = schema.$ref.split("/").at(-1);
    return openapi.components.schemas[name] ?? {};
  }
  return schema;
}

const operations = new Map();
for (const [path, item] of Object.entries(openapi.paths)) {
  for (const method of ["get", "post", "patch", "put", "delete"]) {
    const operation = item[method];
    if (!operation) continue;
    const pathParams = [...path.matchAll(/\{([^}]+)\}/g)].map((match) => match[1]);
    const bodySchema = resolveSchema(
      operation.requestBody?.content?.["application/json"]?.schema,
    );
    const bodyProps = Object.keys(bodySchema.properties ?? {});
    const requiredBody = new Set(bodySchema.required ?? []);
    operations.set(operation.operationId, {
      id: operation.operationId,
      method: method.toUpperCase(),
      path,
      pathParams: new Set(pathParams),
      bodyProps: new Set(bodyProps),
      requiredBody,
    });
  }
}

const failures = [];
const keys = new Set();
const coveredOperations = new Map();
const coveredParams = new Map();

for (const action of actions) {
  const label = action.key || action.operationId;
  if (!action.key || keys.has(action.key)) {
    failures.push(`duplicate or missing action key: ${label}`);
  }
  keys.add(action.key);
  const operation = operations.get(action.operationId);
  if (!operation) {
    failures.push(`${label}: unknown operationId ${action.operationId}`);
    continue;
  }
  if (action.method !== operation.method || action.path !== operation.path) {
    failures.push(
      `${label}: ${action.method} ${action.path} does not match ${operation.method} ${operation.path}`,
    );
  }
  for (const field of ["path_params", "body_params"]) {
    if (!Array.isArray(action[field])) {
      failures.push(`${label}: ${field} must be an array`);
      continue;
    }
    if (new Set(action[field]).size !== action[field].length) {
      failures.push(`${label}: duplicate entries in ${field}`);
    }
  }
  if (failures.at(-1)?.startsWith(label)) continue;

  const pathSet = new Set(action.path_params);
  if (
    pathSet.size !== operation.pathParams.size ||
    [...pathSet].some((name) => !operation.pathParams.has(name))
  ) {
    failures.push(
      `${label}: path params ${[...pathSet].join(",")} do not match ${[...operation.pathParams].join(",")}`,
    );
  }
  const bodySet = new Set(action.body_params);
  for (const name of bodySet) {
    if (!operation.bodyProps.has(name)) {
      failures.push(`${label}: body field ${name} is not in the OpenAPI schema`);
    }
  }
  for (const name of operation.requiredBody) {
    if (!bodySet.has(name)) {
      failures.push(`${label}: missing required body field ${name}`);
    }
  }

  coveredOperations.set(operation.id, true);
  if (!coveredParams.has(operation.id)) coveredParams.set(operation.id, new Set());
  for (const name of pathSet) coveredParams.get(operation.id).add(`path:${name}`);
  for (const name of bodySet) coveredParams.get(operation.id).add(`body:${name}`);
}

for (const operation of operations.values()) {
  if (operation.method === "GET") continue;
  if (!coveredOperations.has(operation.id)) {
    failures.push(`mutation operation not covered by WebUI actions: ${operation.id}`);
    continue;
  }
  const covered = coveredParams.get(operation.id);
  for (const name of operation.pathParams) {
    if (!covered.has(`path:${name}`)) {
      failures.push(`${operation.id}: uncovered path parameter ${name}`);
    }
  }
  for (const name of operation.bodyProps) {
    if (!covered.has(`body:${name}`)) {
      failures.push(`${operation.id}: uncovered body field ${name}`);
    }
  }
}

if (failures.length > 0) {
  console.error(`WebUI/OpenAPI parity failed (${failures.length}):`);
  for (const failure of failures) console.error(`- ${failure}`);
  process.exit(1);
}

const mutationCount = [...operations.values()].filter((op) => op.method !== "GET").length;
console.log(
  `WebUI/OpenAPI parity ok: ${actions.length} actions cover ${mutationCount} mutation operations`,
);
