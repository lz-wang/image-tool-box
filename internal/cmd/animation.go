package cmd

import (
	"context"
	"fmt"

	"github.com/urfave/cli/v3"
	"imagetoolbox/internal/animation"
)

func newAnimationCommand() *cli.Command {
	group := &cli.Command{Name: "animation", Category: categoryImageTransforms, Usage: "Extract, assemble and edit GIF, WebP and APNG animations"}
	loop := func(required bool) cli.Flag {
		return &cli.IntFlag{Name: "loop", Required: required, Usage: "Total plays, or 0 for infinite playback"}
	}
	add := func(name, usage, args string, flags ...cli.Flag) {
		group.Commands = append(group.Commands, &cli.Command{Name: name, Usage: usage, ArgsUsage: args, Flags: flags, Action: func(ctx context.Context, c *cli.Command) error {
			src, dst, err := sourceDestinationArgs(c, true)
			if err != nil {
				return operationError("animation "+name, err)
			}
			o := animation.EditOptions{Runtime: animation.Runtime{Context: ctx}, Loop: c.Int("loop"), FPS: c.Float64("fps"), Factor: c.Float64("factor"), Start: c.Duration("start"), Duration: c.Duration("duration")}
			if c.IsSet("frame") {
				i := c.Int("frame")
				o.Index = &i
			}
			if c.IsSet("time") {
				t := c.Duration("time")
				o.Time = &t
			}
			if err = animation.Edit(name, src, dst, o); err != nil {
				return operationError("animation "+name, err)
			}
			_, err = fmt.Fprintln(c.Writer, dst)
			return err
		}})
	}
	const files = "<src> <dst>"
	add("extract", "Select one displayed frame by index or time", files,
		&cli.IntFlag{Name: "frame", Usage: "Zero-based index"},
		&cli.DurationFlag{Name: "time", Usage: "Time within one play, e.g. 150ms"})
	add("split", "Write all displayed frames as PNG files in a new directory", "<src> <directory>")
	add("create", "Read equal-sized JPEG, PNG or WebP stills in filename order", "<directory> <dst>",
		&cli.Float64Flag{Name: "fps", Usage: "Frames per second", Value: 10}, loop(false))
	add("speed", "Multiply the playback rate", files, &cli.Float64Flag{Name: "factor", Usage: "Positive speed multiplier", Required: true})
	add("loop", "Set the total number of plays", files, loop(true))
	add("trim", "Keep a time interval within one play", files, &cli.DurationFlag{Name: "start", Usage: "Start time"}, &cli.DurationFlag{Name: "duration", Usage: "Length, e.g. 2.5s", Required: true})
	add("reverse", "Reverse the displayed frames with their delays", files)
	return group
}
