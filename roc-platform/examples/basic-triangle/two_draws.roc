# Not an example: two draws of the triangle, built from a tuple of render
# graphs. `roc test` runs its expectations; `roc check` must accept it.
app [game] { pf: platform "../../platform/main.roc" }

import pf.Game
import pf.GraphSet
import pf.RasterState
import pf.RenderGraph
import pf.ResourcePlanner
import pf.ShaderReflection exposing [Float4x4]

import Generated/BasicTriangle

game : Game
game = Game.new({ init!, graphs, draw })

init! : {} => Game.Init
init! = |_| Game.Init.titled("two draws")

draw = |_frame| two_draws(filled(0.0), filled(1.0))

two_draws : BasicTriangle.TriangleParamsData, BasicTriangle.TriangleParamsData -> GraphSet.Submission(_)
two_draws = |first_params, second_params| graphs.draw((first_params, second_params))

vertex = { position: { x: 0.0, y: 0.0, z: 0.0 }, color: { x: 0.0, y: 0.0, z: 0.0 } }

## The planner after the triangle's buffers, kept for the negative
## expectations, which grow their own copies of it.
(buffers_planner, triangle_buffers, Ok(graphs)) = {
	var $planner = ResourcePlanner.empty
	($planner, vertices) = $planner.singleton_buffer(
		"vertices",
		BasicTriangle.Vertex.packer,
		[vertex, vertex, vertex],
	)
	($planner, indices) = $planner.index_buffer("indices", [0, 1, 2], 3)
	buffers = { vertices, indices }
	with_buffers = $planner
	($planner, first) = draw_triangle($planner, "first", buffers)
	($planner, second) = draw_triangle($planner, "second", buffers)
	graph = RenderGraph.new($planner, RenderGraph.from_tuple_2((first, second))).map_ok(GraphSet.single)

	(with_buffers, buffers, graph)
}

## The triangle's vertex and index buffers.
TriangleBuffers : {
	vertices : ResourcePlanner.SingletonSlot(BasicTriangle.Vertex),
	indices : ResourcePlanner.IndexBufferSlot,
}

## Declares a uniform buffer and a pipeline that reads it, and draws the
## triangle with them, so each draw takes its own frame value.
draw_triangle : ResourcePlanner, Str, TriangleBuffers -> (ResourcePlanner, RenderGraph(BasicTriangle.TriangleParamsData))
draw_triangle = |planner, name, buffers| {
	var $planner = planner
	($planner, params) = $planner.uniform_buffer(name, BasicTriangle.params)
	($planner, pipeline) = $planner.graphics_pipeline(
		{ name, shader: BasicTriangle.shader, uniform: params, raster: RasterState.default },
	)
	bindings = { vertices: buffers.vertices.addr() }
	node = RenderGraph.draw_indexed(pipeline, buffers.indices, params, bindings)

	($planner, node)
}

filled : F32 -> BasicTriangle.TriangleParamsData
filled = |value| {
	matrix : Float4x4
	matrix = {
		row_0: { x: value, y: value, z: value, w: value },
		row_1: { x: value, y: value, z: value, w: value },
		row_2: { x: value, y: value, z: value, w: value },
		row_3: { x: value, y: value, z: value, w: value },
	}

	{ mvp: { model: matrix, view: matrix, proj: matrix } }
}

## Each tuple position supplies its own draw's value, in declaration order.
expect
	two_draws(filled(0.0), filled(1.0)).to_host()
		== { graph_id: 0, values: [Bytes(filled(0.0).to_bytes()), Bytes(filled(1.0).to_bytes())] }

expect two_draws(filled(0.0), filled(1.0)).to_host() != two_draws(filled(1.0), filled(0.0)).to_host()

expect
	match Game.host_config(game).graphs {
		[host] => host.pipelines.len() == 2 and host.uniform_buffers.len() == 2 and host.buffers.len() == 2
		_ => Bool.False
	}

## An index range past the end of its index buffer is rejected with the
## validator's message.
expect {
	var $planner = buffers_planner
	($planner, params) = $planner.uniform_buffer("range", BasicTriangle.params)
	($planner, pipeline) = $planner.graphics_pipeline(
		{ name: "range", shader: BasicTriangle.shader, uniform: params, raster: RasterState.default },
	)
	node = RenderGraph.draw_index_range(pipeline, triangle_buffers.indices, params, 2, 5, { vertices: triangle_buffers.vertices.addr() })

	match RenderGraph.new($planner, node) {
		Err(InvalidRenderGraph(message)) => message.contains("index range [2, 2 + 5) is out of bounds for an index buffer of 3 indices")
		Ok(_) => Bool.False
	}
}

## An index at or past the vertex count is rejected with the validator's
## message, naming the buffer, position, index, and vertex count.
expect {
	var $planner = buffers_planner
	($planner, out_of_bounds) = $planner.index_buffer("out_of_bounds", [0, 1, 3], 3)
	($planner, params) = $planner.uniform_buffer("bounds", BasicTriangle.params)
	($planner, pipeline) = $planner.graphics_pipeline(
		{ name: "bounds", shader: BasicTriangle.shader, uniform: params, raster: RasterState.default },
	)
	node = RenderGraph.draw_indexed(pipeline, out_of_bounds, params, { vertices: triangle_buffers.vertices.addr() })

	match RenderGraph.new($planner, node) {
		Err(InvalidRenderGraph(message)) => message.contains("index buffer out_of_bounds index 3 at position 2 is not below its vertex count 3")
		Ok(_) => Bool.False
	}
}
