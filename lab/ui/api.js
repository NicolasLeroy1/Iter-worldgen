// HTTP v2 project, job, archive, and cached mesh API client.

export async function successful(response) {
  if (!response.ok) {
    const detail = await response.text();
    let value;
    try {
      value = JSON.parse(detail);
    } catch {}
    throw Error(value?.error || value?.message || detail || "Requête interrompue.");
  }
  return response;
}

export function jsonPost(path, body) {
  return fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  }).then(successful);
}

export function cancelJob(job) {
  if (!job) return;
  job.canceled = true;
  if (job.id) {
    fetch("/api/v2/jobs/" + encodeURIComponent(job.id), { method: "DELETE" }).catch(() => {});
  }
}

export async function runJob(job, body, onProgress = () => {}) {
  const started = await (await jsonPost("/api/v2/jobs", body)).json();
  if (!started.id) throw Error("Le calcul n’a pas reçu d’identifiant.");
  job.id = started.id;
  if (job.canceled) {
    cancelJob(job);
    return null;
  }
  const route = "/api/v2/jobs/" + encodeURIComponent(job.id);
  while (!job.canceled) {
    const state = await (await fetch(route).then(successful)).json();
    if (state.status === "succeeded") return fetch(route + "/result").then(successful);
    if (state.status === "failed") throw Error(state.error || "Calcul interrompu.");
    if (state.status === "cancelled") return null;
    if (typeof state.progress === "number") onProgress(state.progress * 100);
    await new Promise(resolve => setTimeout(resolve, 180));
  }
  return null;
}

export async function fetchJobSurfaceMesh(jobId) {
  const response = await fetch(`/api/v2/jobs/${encodeURIComponent(jobId)}/surface-mesh`).then(successful);
  return new Float32Array(await response.arrayBuffer());
}

export async function fetchJobTreeMesh(jobId, plantId) {
  const response = await fetch(`/api/v2/jobs/${encodeURIComponent(jobId)}/tree-mesh/${encodeURIComponent(plantId)}`).then(successful);
  return new Float32Array(await response.arrayBuffer());
}
