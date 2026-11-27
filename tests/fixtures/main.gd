extends Control

@onready var status_label: Label = $UI/StatusLabel
@onready var input_field: LineEdit = $UI/InputField
@onready var submit_button: Button = $UI/SubmitButton

var click_count: int = 0
var last_input_text: String = ""


func _ready() -> void:
	submit_button.pressed.connect(_on_submit_pressed)
	input_field.text_changed.connect(_on_input_text_changed)
	print("Fixture Main ready")


func _on_input_text_changed(new_text: String) -> void:
	last_input_text = new_text
	status_label.text = "Typing: " + new_text
	print("Input changed: ", new_text)


func _on_submit_pressed() -> void:
	click_count += 1
	var submitted := input_field.text.strip_edges()
	if submitted.is_empty():
		status_label.text = "Submitted: (empty) #" + str(click_count)
		push_warning("Submit pressed with empty input")
	else:
		status_label.text = "Submitted: " + submitted
	print("Submit pressed count=", click_count, " text=", submitted)
