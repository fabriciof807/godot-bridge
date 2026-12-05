extends Node

const Assert = preload("res://addons/godot_bridge/testing/assert.gd")


func test_a_leaves_leak() -> void:
	var n := Node.new()
	n.name = "Leak"
	add_child(n)
	Assert.eq(get_child_count(), 1)
	Assert.is_true(false, "leak left behind")


func test_b_leak_gone() -> void:
	Assert.eq(get_node_or_null("Leak"), null)
	Assert.eq(get_child_count(), 0)
