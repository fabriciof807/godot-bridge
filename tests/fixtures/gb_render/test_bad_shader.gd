extends Node


func test_bad_shader_renders_without_errors() -> void:
	var mi := MeshInstance3D.new()
	mi.mesh = BoxMesh.new()
	mi.material_override = load("res://gb_render/bad_shader.tres")
	add_child(mi)
	for i in 5:
		await RenderingServer.frame_post_draw
