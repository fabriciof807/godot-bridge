extends RefCounted
## Shared Performance + RenderingServer frame sampler used by both
## isolated profiling (collector.gd) and live runtime profiling (runtime_probe.gd).

const SOFTWARE_ADAPTER_MARKERS := [
	"llvmpipe",
	"lavapipe",
	"swiftshader",
	"softpipe",
	"microsoft basic render",
]


func sample(tree: SceneTree, opts: Dictionary) -> Dictionary:
	var warmup_frames := maxi(0, int(opts.get("warmup_frames", 60)))
	var sample_frames := maxi(1, int(opts.get("sample_frames", 180)))
	var min_warmup_ms := maxi(0, int(opts.get("min_warmup_ms", 0)))
	var min_sample_ms := maxi(0, int(opts.get("min_sample_ms", 0)))
	var is_headless := DisplayServer.get_name().to_lower() == "headless"

	var vp_rid: RID = RID()
	if not is_headless and tree.root != null:
		vp_rid = tree.root.get_viewport_rid()
		if vp_rid.is_valid():
			RenderingServer.viewport_set_measure_render_time(vp_rid, true)

	var warmup_start_ms := Time.get_ticks_msec()
	var warmed := 0
	while warmed < warmup_frames or (min_warmup_ms > 0 and (Time.get_ticks_msec() - warmup_start_ms) < min_warmup_ms):
		await tree.process_frame
		warmed += 1

	var orphan_start := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))

	var frame_ms: Array[float] = []
	var process_ms: Array[float] = []
	var physics_ms: Array[float] = []
	var render_cpu_ms: Array[float] = []
	var render_gpu_ms: Array[float] = []
	var draw_calls: Array[float] = []
	var primitives: Array[float] = []
	var memory_static_mb: Array[float] = []
	var vram_mb: Array[float] = []
	var nodes: Array[float] = []

	var sample_start_ms := Time.get_ticks_msec()
	var prev_usec := Time.get_ticks_usec()
	var gpu_nonzero := false
	var sampled := 0

	while sampled < sample_frames or (min_sample_ms > 0 and (Time.get_ticks_msec() - sample_start_ms) < min_sample_ms):
		await tree.process_frame
		sampled += 1
		var now_usec := Time.get_ticks_usec()
		var dt_ms := float(now_usec - prev_usec) / 1000.0
		prev_usec = now_usec

		frame_ms.append(dt_ms)
		process_ms.append(Performance.get_monitor(Performance.TIME_PROCESS) * 1000.0)
		physics_ms.append(Performance.get_monitor(Performance.TIME_PHYSICS_PROCESS) * 1000.0)
		memory_static_mb.append(Performance.get_monitor(Performance.MEMORY_STATIC) / 1048576.0)
		nodes.append(Performance.get_monitor(Performance.OBJECT_NODE_COUNT))

		if not is_headless:
			draw_calls.append(Performance.get_monitor(Performance.RENDER_TOTAL_DRAW_CALLS_IN_FRAME))
			primitives.append(Performance.get_monitor(Performance.RENDER_TOTAL_PRIMITIVES_IN_FRAME))
			vram_mb.append(Performance.get_monitor(Performance.RENDER_VIDEO_MEM_USED) / 1048576.0)
			if vp_rid.is_valid():
				render_cpu_ms.append(RenderingServer.viewport_get_measured_render_time_cpu(vp_rid))
				var gpu_t := RenderingServer.viewport_get_measured_render_time_gpu(vp_rid)
				if gpu_t > 0.0:
					gpu_nonzero = true
				render_gpu_ms.append(gpu_t)

	var sample_duration_ms := Time.get_ticks_msec() - sample_start_ms
	var orphan_end := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))

	var adapter := "" if is_headless else RenderingServer.get_video_adapter_name()
	var adapter_lower := adapter.to_lower()
	var is_software := false
	for marker in SOFTWARE_ADAPTER_MARKERS:
		if adapter_lower.contains(marker):
			is_software = true
			break

	var renderer := "headless"
	if not is_headless:
		if RenderingServer.has_method(&"get_current_rendering_method"):
			renderer = str(RenderingServer.call(&"get_current_rendering_method"))
		else:
			renderer = "render"

	var refresh_hz: Variant = null
	var vsync := false
	if not is_headless:
		var hz := DisplayServer.screen_get_refresh_rate()
		if hz > 0.0:
			refresh_hz = hz
		vsync = DisplayServer.window_get_vsync_mode() != DisplayServer.VSYNC_DISABLED

	var samples := {
		"frame_ms": frame_ms,
		"process_ms": process_ms,
		"physics_ms": physics_ms,
		"render_cpu_ms": null if is_headless else render_cpu_ms,
		# Treat GPU time as null when headless or when the renderer/driver does not support
		# GPU timestamp queries (all-zero readings), avoiding misleading 0.0ms reports.
		"render_gpu_ms": render_gpu_ms if (not is_headless and gpu_nonzero) else null,
		"draw_calls": null if is_headless else draw_calls,
		"primitives": null if is_headless else primitives,
		"memory_static_mb": memory_static_mb,
		"vram_mb": null if is_headless else vram_mb,
		"nodes": nodes,
	}

	var env := {
		"renderer": renderer,
		"video_adapter": adapter,
		"software_renderer": is_software,
		"refresh_rate_hz": refresh_hz,
		"vsync": vsync,
		"unbounded": bool(opts.get("unbounded", false)),
		"seed": int(opts.get("seed", 42)),
		"warmup_frames": warmed,
		"sample_frames": sampled,
		"sample_duration_ms": sample_duration_ms,
	}

	return {
		"environment": env,
		"samples": samples,
		"leaks": {
			"orphan_nodes_start": orphan_start,
			"orphan_nodes_end": orphan_end,
			"orphan_nodes_after_teardown": null,
		},
	}
