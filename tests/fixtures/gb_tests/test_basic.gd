const Assert = preload("res://addons/godot_bridge/testing/assert.gd")

var before_count := 0
var after_count := 0


func before_each() -> void:
	before_count += 1


func after_each() -> void:
	after_count += 1


func test_pass() -> void:
	Assert.eq(1 + 1, 2)


func test_eq_fails() -> void:
	Assert.eq(1, 2)


func test_approx() -> void:
	Assert.approx(0.1 + 0.2, 0.3)


func test_push_error() -> void:
	push_error("gb boom")


func test_null_access() -> void:
	var o = null
	print(o.missing_prop)


func test_coroutine() -> void:
	await Engine.get_main_loop().process_frame
	Assert.is_true(true)


func test_hooks_count() -> void:
	# 7th test overall: before_each ran 7 times, after_each 6 times so far.
	Assert.eq(before_count, 7)
	Assert.eq(after_count, 6)
