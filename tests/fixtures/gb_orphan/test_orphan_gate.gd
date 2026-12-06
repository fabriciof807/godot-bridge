extends Node

const Assert = preload("res://addons/godot_bridge/testing/assert.gd")


func test_queue_free_is_not_orphan() -> void:
	var n := Node.new()
	add_child(n)
	n.queue_free()
	Assert.is_true(true)


func test_leaks_orphan_node() -> void:
	var _leaked := Node.new()
	Assert.is_true(true)
