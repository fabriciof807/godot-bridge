@tool
class_name CommandRegistry
extends RefCounted

## Lightweight command registry shared between EditorPlugin and RuntimeProbe.
## Handlers must have signature: func(params: Dictionary, respond: Callable) -> void
## where respond is called as respond.call(ok: bool, payload: Dictionary).

var _handlers: Dictionary = {}


func register(cmd: String, handler: Callable) -> void:
	_handlers[cmd] = handler


func unregister(cmd: String) -> void:
	_handlers.erase(cmd)


func has_command(cmd: String) -> bool:
	return _handlers.has(cmd)


func commands() -> PackedStringArray:
	var list := PackedStringArray()
	for key in _handlers.keys():
		list.append(str(key))
	return list


func dispatch(cmd: String, params: Dictionary, respond: Callable) -> void:
	if not _handlers.has(cmd):
		respond.call(false, {
			"code": "UNKNOWN_COMMAND",
			"message": "Unknown command: %s" % cmd,
			"details": {"cmd": cmd},
		})
		return
	var handler: Callable = _handlers[cmd]
	handler.call(params, respond)
